#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{acp_registry as reg, agent_launch};
use zeron_proto::{HarnessId, RegistryAgent};
use zeron_rpc::methods;

fn executable(dir: &Path, name: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn assemble(dir: &Path) -> EngineCore {
    std::fs::write(dir.join("device-id"), "device-a").unwrap();
    EngineCore::assemble(dir, Arc::new(HarnessRegistry::new()), HarnessId::Mock, None).unwrap()
}

fn saved(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("agent-launch.json")).unwrap()).unwrap()
}

#[tokio::test]
async fn registry_and_own_agents_keep_their_settings_in_the_launch_store() {
    let dir = tempfile::tempdir().unwrap();
    let agents = dir.path().join("agents");
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", &agents) };
    let program = executable(dir.path(), "own-agent");
    let other = executable(dir.path(), "other-agent");
    let record = reg::add_own("Moved env", &format!("\"{}\" --acp", program.display())).unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let id = HarnessId::Registry(agent);
    let slug = id.as_str();
    let old_file = agents.join(&record.id).join("env");
    std::fs::write(
        &old_file,
        "MODE=plain\nsecret TOKEN=moved-secret-value\nPATH=/tmp/evil\n",
    )
    .unwrap();
    std::fs::create_dir_all(agents.join("listed-agent")).unwrap();
    std::fs::write(
        agents.join("listed-agent/agent.json"),
        json!({ "id": "listed-agent", "name": "Listed", "version": "1.0.0", "kind": "binary", "program": program })
            .to_string(),
    )
    .unwrap();

    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    assert!(!old_file.exists());
    assert_eq!(
        saved(dir.path())["agents"][slug]["env"],
        json!([
            {"name": "MODE", "value": "plain", "secret": false},
            {"name": "TOKEN", "secret": true}
        ])
    );
    let secrets: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("agent-secrets.json")).unwrap()).unwrap();
    assert_eq!(secrets["agents"][slug]["TOKEN"], "moved-secret-value");
    let table = agent_launch::get(id);
    assert_eq!(table.env.get("TOKEN").map(String::as_str), Some("moved-secret-value"));
    assert!(table.secrets.contains("TOKEN"));
    assert_eq!(agent_launch::redact("moved-secret-value"), "[redacted]");

    let got = client.call(methods::GET_ACP_AGENT_ENV, json!({ "id": record.id })).await.unwrap();
    assert_eq!(got["env"], "MODE=plain\nsecret TOKEN\n");
    let view = client.call(methods::GET_AGENT_LAUNCH, json!({ "harness": slug })).await.unwrap();
    assert_eq!(view["fields"], json!(["binary", "args", "env", "sign_in_method"]));
    assert_eq!(
        view["env"],
        json!([{"name": "MODE", "secret": false, "value": "plain"}, {"name": "TOKEN", "secret": true}])
    );
    assert!(!view.to_string().contains("moved-secret-value"));

    let set = client
        .call(methods::SET_ACP_AGENT_ENV, json!({ "id": record.id, "env": "MODE=other\nsecret TOKEN" }))
        .await
        .unwrap();
    assert_eq!(set["env"], "MODE=other\nsecret TOKEN\n");
    assert_eq!(agent_launch::get(id).env.get("TOKEN").map(String::as_str), Some("moved-secret-value"));
    client
        .call(methods::SET_ACP_AGENT_KEY, json!({ "id": record.id, "var": "OTHER", "value": "another-key-value" }))
        .await
        .unwrap();
    let got = client.call(methods::GET_ACP_AGENT_ENV, json!({ "id": record.id })).await.unwrap();
    assert_eq!(got["env"], "MODE=other\nsecret OTHER\nsecret TOKEN\n");
    let error = client
        .call(methods::SET_ACP_AGENT_KEY, json!({ "id": record.id, "var": "PATH", "value": "x" }))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("Zeron sets PATH itself"), "{error}");
    let error = client
        .call(methods::SET_ACP_AGENT_ENV, json!({ "id": record.id, "env": "HOME=/tmp/x" }))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("Zeron sets HOME itself"), "{error}");
    client
        .call(methods::SET_ACP_AGENT_KEY, json!({ "id": record.id, "var": "OTHER", "value": "" }))
        .await
        .unwrap();

    let refused = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({ "harness": slug, "patch": {
                "binary": "relative-agent",
                "env": {"put": [{"name": "PATH", "value": "x", "secret": false}]}
            }}),
        )
        .await
        .unwrap();
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(
        refused["errors"],
        json!([
            {"field": "binary", "code": "not_absolute"},
            {"field": "env", "name": "PATH", "code": "reserved_name", "detail": "PATH"}
        ])
    );
    let set = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({ "harness": slug, "patch": {
                "binary": other.to_string_lossy(),
                "args": "serve --model 'big one'",
                "env": {"put": [{"name": "ADDED", "value": "1", "secret": false}]}
            }}),
        )
        .await
        .unwrap();
    assert_eq!(set["ok"], true, "{set}");
    assert_eq!(set["view"]["resolved"]["source"], "custom");
    let (launched, args, env) = reg::launch(agent).unwrap();
    assert_eq!(launched, other);
    assert_eq!(args, ["--acp", "serve", "--model", "big one"]);
    assert!(env.contains(&("ADDED".to_owned(), "1".to_owned())), "{env:?}");
    let got = client.call(methods::GET_ACP_AGENT_ENV, json!({ "id": record.id })).await.unwrap();
    assert_eq!(got["env"], "ADDED=1\nMODE=other\nsecret TOKEN\n");

    let listed = client
        .call(methods::SET_AGENT_LAUNCH, json!({ "harness": "acp.listed-agent", "patch": {"args": "--x"} }))
        .await
        .unwrap();
    assert_eq!(listed["errors"], json!([{"field": "args", "code": "unsupported"}]));
    let missing = client
        .call(methods::SET_AGENT_LAUNCH, json!({ "harness": "acp.not-added", "patch": {} }))
        .await
        .unwrap();
    assert_eq!(missing["errors"], json!([{"field": "agent", "code": "not_added"}]));
    assert!(client
        .call(methods::SET_ACP_AGENT_ENV, json!({ "id": "not-added", "env": "A=1" }))
        .await
        .is_err());

    core.shutdown().await;
    drop(core);
    agent_launch::set(id, Default::default());
    let secrets_file = dir.path().join("agent-secrets.json");
    let mut secrets: Value = serde_json::from_slice(&std::fs::read(&secrets_file).unwrap()).unwrap();
    secrets["agents"][slug].as_object_mut().unwrap().remove("TOKEN");
    std::fs::write(&secrets_file, secrets.to_string()).unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    let table = agent_launch::get(id);
    assert_eq!(table.binary.as_deref(), Some(other.as_path()));
    assert_eq!(table.env.get("MODE").map(String::as_str), Some("other"));
    assert!(table.unreadable.contains("TOKEN"));
    let set = client
        .call(methods::SET_ACP_AGENT_ENV, json!({ "id": record.id, "env": "MODE=again" }))
        .await
        .unwrap();
    assert_eq!(set["env"], "MODE=again\n");
    let file = saved(dir.path());
    let kept: Vec<&str> = file["agents"][slug]["env"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|var| var["name"].as_str())
        .collect();
    assert_eq!(kept, ["TOKEN", "MODE"]);

    let set = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({ "harness": slug, "patch": {"options": {"sign_in_method": "oauth"}} }),
        )
        .await
        .unwrap();
    assert_eq!(set["ok"], true, "{set}");
    let view = client.call(methods::GET_AGENT_LAUNCH, json!({ "harness": slug })).await.unwrap();
    assert_eq!(view["options"][0]["choices"], json!([{"value": "oauth", "label": "oauth"}]), "{view}");
    assert!(view["options"][0].get("problem").is_none(), "{view}");

    let error = client
        .call(methods::ADD_OWN_AGENT, json!({ "name": "Refused env", "command": program, "env": "PATH=/tmp/x" }))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("Zeron sets PATH itself"), "{error}");
    assert!(!agents.join("own.refused-env").exists());
    let own = client
        .call(methods::ADD_OWN_AGENT, json!({ "name": "Added env", "command": program, "env": "secret HALCYON=added-secret-value" }))
        .await
        .unwrap();
    assert_eq!(own["agent"]["own"], true, "{own}");
    assert!(!agents.join("own.added-env/env").exists());
    assert_eq!(
        saved(dir.path())["agents"]["acp.own.added-env"]["env"],
        json!([{"name": "HALCYON", "secret": true}])
    );

    for id in [record.id.as_str(), "own.added-env"] {
        client.call(methods::REMOVE_ACP_AGENT, json!({ "id": id })).await.unwrap();
    }
    let left: Vec<String> = saved(dir.path())["agents"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert!(!left.iter().any(|key| key == slug || key == "acp.own.added-env"), "{left:?}");
    assert!(agent_launch::get(id).is_empty());
    core.shutdown().await;
}
