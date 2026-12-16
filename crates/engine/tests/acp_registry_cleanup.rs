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
    drop(core);

    let imported = own("Imported once", &program);
    let imported_id = HarnessId::Registry(imported);
    let imported_dir = agents.join(imported.registry_id());
    std::fs::write(imported_dir.join("env"), "MODE=plain\nKEEP=1\n").unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    assert!(!imported_dir.join("env").exists());
    assert_eq!(agent_launch::get(imported_id).env.get("MODE").map(String::as_str), Some("plain"));
    std::fs::write(imported_dir.join("env.importing"), "MODE=plain\nKEEP=1\n").unwrap();
    let set = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({ "harness": imported_id.as_str(), "patch": {"env": {"remove": ["MODE", "KEEP"]}} }),
        )
        .await
        .unwrap();
    assert_eq!(set["ok"], true, "{set}");
    core.shutdown().await;
    drop(core);
    let registry = Arc::new(HarnessRegistry::new());
    let core = EngineCore::assemble(dir.path(), registry.clone(), HarnessId::Mock, None).unwrap();
    assert!(!imported_dir.join("env.importing").exists());
    assert!(agent_launch::get(imported_id).env.is_empty());
    assert!(reg::launch(imported).unwrap().2.is_empty());
    core.shutdown().await;
    drop(core);
    std::fs::write(imported_dir.join("env"), "MODE=downgraded\n").unwrap();
    let registry = Arc::new(HarnessRegistry::new());
    let core = EngineCore::assemble(dir.path(), registry.clone(), HarnessId::Mock, None).unwrap();
    let client = zeron_rpc::memory_client(core.rpc_service());
    assert!(!imported_dir.join("env").exists() && !imported_dir.join("env.importing").exists());
    assert_eq!(reg::launch(imported).unwrap().2, [("MODE".to_owned(), "downgraded".to_owned())]);

    registry.set_enabled(imported_id, false).unwrap();
    std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o555)).unwrap();
    let refused = client
        .call(methods::REMOVE_ACP_AGENT, json!({ "id": imported.registry_id() }))
        .await;
    std::fs::set_permissions(&agents, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !is_root {
        assert!(refused.is_err());
        assert!(reg::record(imported).is_some());
        assert!(registry.descriptors_for(true).iter().any(|d| d.id == imported_id));
        assert!(!registry.enabled_set().contains(&imported_id));
    }

    let locked = own("Locked files", &program);
    let locked_dir = agents.join(locked.registry_id());
    std::fs::write(locked_dir.join("notes"), "kept").unwrap();
    std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let removed = client.call(methods::REMOVE_ACP_AGENT, json!({ "id": locked.registry_id() })).await;
    let left: Vec<PathBuf> = std::fs::read_dir(&agents)
        .unwrap()
        .filter_map(Result::ok)
        .map(|d| d.path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(".removing-"))
        .collect();
    for dir in left.iter().chain([&locked_dir]).filter(|d| d.exists()) {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    removed.unwrap();
    assert!(reg::record(locked).is_none());
    assert!(!reg::records().iter().any(|r| r.id == locked.registry_id()));
    assert!(!locked_dir.exists());
    core.shutdown().await;
    drop(core);
    let core = assemble(dir.path());
    assert!(left.iter().all(|dir| !dir.exists()), "{left:?}");
    core.shutdown().await;
}
