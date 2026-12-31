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
    let record = reg::add_own("Moved env", &format!("\"{}\" --acp", program.display())).unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let id = HarnessId::Registry(agent);
    let slug = id.as_str();
    let old_file = agents.join(&record.id).join("env");
    std::fs::write(&old_file, "MODE=plain\nsecret TOKEN=moved-secret-value\nPATH=/tmp/evil\n").unwrap();
    // Settings left behind under an id must not reach the agent added under it.
    std::fs::write(
        dir.path().join("agent-launch.json"),
        json!({ "version": 1, "agents": { "acp.own.added-env": {
            "env": [{ "name": "LEFT", "value": "old", "secret": false }]
        }}})
        .to_string(),
    )
    .unwrap();

    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    assert!(!old_file.exists(), "moved once");
    let kept = std::fs::read_to_string(old_file.with_file_name("env.old")).unwrap();
    assert!(kept.contains("PATH=/tmp/evil"), "a refused variable isn't thrown away");
    assert_eq!(
        saved(dir.path())["agents"][slug]["env"],
        json!([
            {"name": "MODE", "value": "plain", "secret": true},
            {"name": "TOKEN", "value": "moved-secret-value", "secret": true}
        ])
    );
    // An older build writes another file after the first migration. Import
    // missing names, never replace a current value, and never replace a backup.
    core.shutdown().await;
    drop(client);
    drop(core);
    let legacy = "MODE=older-value\nNEW_KEY=older-key\nPATH=/blocked\n1INVALID=keep-me\n";
    std::fs::write(&old_file, legacy).unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    let vars = saved(dir.path())["agents"][slug]["env"].as_array().unwrap().clone();
    assert!(vars.iter().any(|v| v["name"] == "MODE" && v["value"] == "plain"));
    assert!(vars.iter().any(|v| v["name"] == "NEW_KEY" && v["value"] == "older-key"));
    let backup = old_file.with_file_name("env.old.1");
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), legacy);
    assert_eq!(std::fs::read_to_string(old_file.with_file_name("env.old")).unwrap(), kept);
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(backup).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let view = client.call(methods::GET_AGENT_LAUNCH, json!({ "harness": slug })).await.unwrap();
    assert_eq!(view["fields"], json!(["binary", "args", "env", "sign_in_method"]));
    assert!(!view.to_string().contains("moved-secret-value"), "{view}");

    let set_key = |var: &'static str, value: &'static str| {
        client.call(methods::SET_ACP_AGENT_KEY, json!({ "id": record.id, "var": var, "value": value }))
    };
    set_key("OTHER", "another-key-value").await.unwrap();
    let env = agent_launch::get(id).env.clone();
    assert_eq!(env.get("OTHER").map(String::as_str), Some("another-key-value"));
    assert!(agent_launch::get(id).secrets.contains("OTHER"));
    let error = set_key("PATH", "x").await.unwrap_err().to_string();
    assert!(error.contains("Zeron sets PATH itself"), "{error}");
    set_key("OTHER", "").await.unwrap();
    assert!(!agent_launch::get(id).env.contains_key("OTHER"));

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
    assert_eq!(
        saved(dir.path())["agents"]["acp.own.added-env"]["env"],
        json!([{"name": "HALCYON", "value": "added-secret-value", "secret": true}])
    );

    // A removal that fails leaves the agent with its settings.
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = agents.join("own.added-env");
        let mode = |bits| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(bits)).unwrap();
        mode(0o500);
        let refused = client.call(methods::REMOVE_ACP_AGENT, json!({ "id": "own.added-env" })).await;
        mode(0o700);
        assert!(refused.is_err(), "{refused:?}");
        assert!(saved(dir.path())["agents"]["acp.own.added-env"].is_object());
        let added = HarnessId::from_slug("acp.own.added-env").unwrap();
        assert!(!agent_launch::get(added).is_empty());
    }

    for id in [record.id.as_str(), "own.added-env"] {
        client.call(methods::REMOVE_ACP_AGENT, json!({ "id": id })).await.unwrap();
    }
    assert_eq!(saved(dir.path())["agents"], json!({}));
    assert!(agent_launch::get(id).is_empty());
    assert!(!agents.join(&record.id).exists());
    core.shutdown().await;
}
