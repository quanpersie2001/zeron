#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{acp_registry as reg, agent_launch};
use zeron_proto::{HarnessId, RegistryAgent};
use zeron_rpc::methods;

fn executable(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(
        &path,
        r#"#!/bin/sh
while IFS= read -r line; do
    case "$line" in
        *'"method":"initialize"'*)
            printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{},"agentInfo":{"name":"halcyon","version":"1.0.0"}}}'
            ;;
        *'"method":"session/new"'*)
            printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"fake","models":{"availableModels":[{"modelId":"grok-4.5","name":"Grok 4.5"}],"currentModelId":"grok-4.5"}}}'
            ;;
    esac
done
"#,
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn assemble(dir: &Path) -> EngineCore {
    std::fs::write(dir.join("device-id"), "device-a").unwrap();
    EngineCore::assemble(dir, Arc::new(HarnessRegistry::new()), HarnessId::Mock, None).unwrap()
}

fn find<'a>(list: &'a Value, key: &str, id: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find(|entry| entry[key] == id)
}

fn write_managed(root: &Path, id: &str, program: &Path) {
    std::fs::create_dir_all(root.join(id)).unwrap();
    std::fs::write(
        root.join(id).join("agent.json"),
        json!({ "id": id, "name": id, "version": "1.0.0", "kind": "binary", "program": program }).to_string(),
    )
    .unwrap();
}

#[tokio::test]
async fn own_agent_rename_changes_only_the_display_name_and_keeps_identity() {
    let dir = tempfile::tempdir().unwrap();
    let agents = dir.path().join("agents");
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", &agents) };
    let program = executable(dir.path(), "halcyon-bin");
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());

    let added = client
        .call(
            methods::ADD_OWN_AGENT,
            json!({
                "name": "Halcyon agent",
                "command": format!("\"{}\" --acp", program.display()),
                "env": "secret HALCYON=rename-secret-value"
            }),
        )
        .await
        .unwrap();
    assert_eq!(added["agent"]["id"], "own.halcyon-agent", "{added}");
    assert_eq!(added["agent"]["harness"], "acp.own.halcyon-agent", "{added}");
    let harness = "acp.own.halcyon-agent";
    let agent = RegistryAgent::new("own.halcyon-agent").unwrap();
    let identity = HarnessId::Registry(agent);
    assert_eq!(identity.as_str(), harness);
    let first_descriptor = find(&added["harnesses"], "id", harness).expect("the added harness");
    assert_eq!(first_descriptor["name"], "Halcyon agent");
    assert_eq!(first_descriptor["canRename"], true, "{first_descriptor}");

    client
        .call(methods::LIST_MODELS, json!({ "harness": harness }))
        .await
        .expect("the own harness resolves before it is renamed");
    let launch = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({ "harness": harness, "patch": { "args": "--verbose 'two words'" } }),
        )
        .await
        .unwrap();
    assert_eq!(launch["ok"], true, "{launch}");
    let mut agent_prefs = serde_json::Map::new();
    agent_prefs.insert(
        harness.to_string(),
        json!({ "default": "grok-4.5", "order": ["grok-4.5"], "hidden": [], "favorites": ["grok-4.5"] }),
    );
    let model_prefs = json!({ "version": 1, "agents": agent_prefs });
    std::fs::write(dir.path().join("agent-models.json"), model_prefs.to_string()).unwrap();
    let launch_before = std::fs::read(dir.path().join("agent-launch.json")).unwrap();
    let secrets_before = std::fs::read(dir.path().join("agent-secrets.json")).unwrap();
    let models_before = std::fs::read(dir.path().join("agent-models.json")).unwrap();
    let record_before = reg::record(agent).unwrap();

    let renamed = client
        .call(methods::RENAME_OWN_AGENT, json!({ "id": "own.halcyon-agent", "name": "  Halcyon Studio  " }))
        .await
        .unwrap();
    assert_eq!(renamed["agent"]["id"], "own.halcyon-agent", "{renamed}");
    assert_eq!(renamed["agent"]["harness"], harness, "{renamed}");
    assert_eq!(renamed["agent"]["name"], "Halcyon Studio", "{renamed}");
    let descriptor = find(&renamed["harnesses"], "id", harness).expect("the same harness after rename");
    assert_eq!(descriptor["name"], "Halcyon Studio", "{descriptor}");
    assert_eq!(descriptor["canRename"], true, "{descriptor}");

    let record = reg::record(agent).unwrap();
    let mut unchanged = record_before.clone();
    unchanged.name = "Halcyon Studio".into();
    assert_eq!(record, unchanged);
    assert!(!agents.join("own.halcyon-studio").exists(), "the id directory did not move");
    assert_eq!(std::fs::read(dir.path().join("agent-launch.json")).unwrap(), launch_before);
    assert_eq!(std::fs::read(dir.path().join("agent-secrets.json")).unwrap(), secrets_before);
    assert_eq!(std::fs::read(dir.path().join("agent-models.json")).unwrap(), models_before);
    assert_eq!(agent_launch::get(identity).args, ["--verbose", "two words"]);

    let listed = client.call(methods::LIST_HARNESSES, json!({ "includeRegistry": true })).await.unwrap();
    let descriptor = find(&listed, "id", harness).expect("the same harness in the catalog");
    assert_eq!(descriptor["name"], "Halcyon Studio", "{descriptor}");
    assert_eq!(descriptor["canRename"], true, "{descriptor}");
    assert!(find(&listed, "id", "acp.own.halcyon-studio").is_none(), "{listed}");
    client
        .call(methods::LIST_MODELS, json!({ "harness": harness }))
        .await
        .expect("the renamed harness resolves again under the same id");
    let view = client.call(methods::GET_AGENT_LAUNCH, json!({ "harness": harness })).await.unwrap();
    assert_eq!(view["args"], "--verbose 'two words'", "{view}");

    let generation = reg::generation(agent);
    let same = client
        .call(methods::RENAME_OWN_AGENT, json!({ "id": "own.halcyon-agent", "name": " Halcyon Studio " }))
        .await
        .unwrap();
    assert_eq!(same["agent"]["name"], "Halcyon Studio", "{same}");
    assert_eq!(reg::generation(agent), generation, "a no-op rename does not look like a mutation");

    let other = client
        .call(
            methods::ADD_OWN_AGENT,
            json!({ "name": "Other agent", "command": format!("\"{}\" --acp", program.display()) }),
        )
        .await
        .unwrap();
    assert_eq!(other["agent"]["id"], "own.other-agent", "{other}");

    let other_id = RegistryAgent::new("own.other-agent").unwrap();
    assert!(matches!(
        reg::rename_own(other_id, "Halcyon Studio", reg::generation(other_id)),
        Err(reg::RenameOwnError::NameInUse(_))
    ));
    assert!(reg::add_own("Halcyon Studio", &program.to_string_lossy()).is_err());

    let long = "x".repeat(81);
    for (name, needle) in [
        ("   ".to_string(), "a name is needed"),
        ("Halcyon\nline".to_string(), "control characters"),
        (long, "80 bytes"),
        ("!!!".to_string(), "letter or digit"),
        ("other agent".to_string(), "already an agent"),
    ] {
        let error = client
            .call(methods::RENAME_OWN_AGENT, json!({ "id": "own.halcyon-agent", "name": name }))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains(needle), "{needle}: {error}");
        assert_eq!(reg::record(agent).unwrap().name, "Halcyon Studio");
    }
    let error = client
        .call(methods::RENAME_OWN_AGENT, json!({ "id": "own.missing", "name": "Missing" }))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("isn't added"), "{error}");

    write_managed(&agents, "listed-agent", &program);
    write_managed(&agents, "claude-acp", &program);
    for id in ["listed-agent", "claude-acp"] {
        let error = client
            .call(methods::RENAME_OWN_AGENT, json!({ "id": id, "name": "Renamed managed" }))
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("only an agent you added"), "{id}: {error}");
    }

    let record_path = agents.join("own.halcyon-agent").join("agent.json");
    let saved_before_failed_write = std::fs::read(&record_path).unwrap();
    let mut readonly = std::fs::metadata(agents.join("own.halcyon-agent")).unwrap().permissions();
    readonly.set_mode(0o555);
    std::fs::set_permissions(agents.join("own.halcyon-agent"), readonly).unwrap();
    let error = client
        .call(methods::RENAME_OWN_AGENT, json!({ "id": "own.halcyon-agent", "name": "Blocked rename" }))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("couldn't be saved"), "{error}");
    assert_eq!(std::fs::read(&record_path).unwrap(), saved_before_failed_write);
    assert!(
        !std::fs::read_dir(agents.join("own.halcyon-agent"))
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with(".agent.json.")),
        "a failed write leaves no temporary agent.json"
    );
    let mut writable = std::fs::metadata(agents.join("own.halcyon-agent")).unwrap().permissions();
    writable.set_mode(0o755);
    std::fs::set_permissions(agents.join("own.halcyon-agent"), writable).unwrap();

    let stale = reg::generation(agent);
    reg::remove_with(agent, || Ok(())).unwrap();
    let readded = reg::add_own("Halcyon agent", &format!("\"{}\" --acp", program.display())).unwrap();
    assert_eq!(readded.id, "own.halcyon-agent");
    let raced = reg::rename_own(agent, "Halcyon Again", stale).unwrap_err();
    assert!(matches!(raced, reg::RenameOwnError::Changed), "{raced:?}");
    assert_eq!(reg::record(agent).unwrap().name, "Halcyon agent");

    core.shutdown().await;
    unsafe { std::env::remove_var("ZERON_AGENTS_DIR") };
}
