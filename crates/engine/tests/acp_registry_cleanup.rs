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

fn own(name: &str, program: &Path) -> RegistryAgent {
    let record = reg::add_own(name, &format!("\"{}\"", program.display())).unwrap();
    RegistryAgent::new(&record.id).unwrap()
}

#[tokio::test]
async fn removed_agents_and_old_variables_files_never_leak_settings() {
    let dir = tempfile::tempdir().unwrap();
    let agents = dir.path().join("agents");
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", &agents) };
    let program = executable(dir.path(), "own-agent");
    let other = executable(dir.path(), "other-agent");
    let launch_file = dir.path().join("agent-launch.json");

    let failed = own("Import fail", &program);
    std::fs::write(agents.join(failed.registry_id()).join("env"), "MODE=plain\n").unwrap();
    std::fs::write(&launch_file, json!({ "version": 999, "agents": {} }).to_string()).unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    let error = reg::launch(failed).unwrap_err().to_string();
    assert!(error.contains("saved variables weren't moved"), "{error}");
    assert!(client
        .call(methods::REMOVE_ACP_AGENT, json!({ "id": failed.registry_id() }))
        .await
        .is_err());
    assert!(reg::record(failed).is_some());
    core.shutdown().await;
    drop(core);

    std::fs::write(
        &launch_file,
        json!({ "version": 1, "agents": { "acp.own.leftover": {
            "binary": other,
            "env": [{ "name": "LEFT", "value": "old", "secret": false }]
        }}})
        .to_string(),
    )
    .unwrap();
    let locked = own("Locked dir", &program);
    let locked_dir = agents.join(locked.registry_id());
    std::fs::write(locked_dir.join("env"), "MODE=locked\n").unwrap();
    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let is_root = unsafe { libc::geteuid() } == 0;
    if !is_root {
        assert!(locked_dir.join("env").exists());
        assert!(saved(dir.path())["agents"].get(HarnessId::Registry(locked).as_str()).is_none());
        let error = reg::launch(locked).unwrap_err().to_string();
        assert!(error.contains("saved variables weren't moved"), "{error}");
    }

    let failed_dir = agents.join(failed.registry_id());
    assert!(!failed_dir.join("env").exists() && !failed_dir.join("env.importing").exists());
    let (_, _, env) = reg::launch(failed).unwrap();
    assert!(env.contains(&("MODE".to_owned(), "plain".to_owned())), "{env:?}");

    let added = client
        .call(methods::ADD_OWN_AGENT, json!({ "name": "Leftover", "command": program }))
        .await
        .unwrap();
    assert_eq!(added["agent"]["id"], "own.leftover", "{added}");
    let leftover = RegistryAgent::new("own.leftover").unwrap();
    assert!(agent_launch::get(HarnessId::Registry(leftover)).is_empty());
    assert!(saved(dir.path())["agents"].get("acp.own.leftover").is_none());
    let (launched, _, env) = reg::launch(leftover).unwrap();
    assert_eq!(launched, program);
    assert!(!env.iter().any(|(name, _)| name == "LEFT"), "{env:?}");

    client
        .call(methods::REMOVE_ACP_AGENT, json!({ "id": failed.registry_id() }))
        .await
        .unwrap();
    assert!(reg::record(failed).is_none());
    assert!(saved(dir.path())["agents"].get(HarnessId::Registry(failed).as_str()).is_none());
    core.shutdown().await;
}
