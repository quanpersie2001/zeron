#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use zeron_harness::agent_launch::{self, AgentLaunch};
use zeron_harness::{AcpHarness, Harness, acp_registry as reg};
use zeron_proto::{HarnessId, RegistryAgent};

fn executable(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn a_registry_agent_reports_its_configured_program_and_waits_for_old_variables() {
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let program = executable(root.path(), "distributed-agent");
    let custom = executable(root.path(), "custom-agent");
    let dir = root.path().join("listed-override");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("agent.json"),
        serde_json::json!({
            "id": "listed-override", "name": "Listed", "version": "1.0.0", "kind": "binary", "program": program
        })
        .to_string(),
    )
    .unwrap();
    let agent = RegistryAgent::new("listed-override").unwrap();
    let id = HarnessId::Registry(agent);
    let harness = AcpHarness::registry(agent, "Listed");
    assert_eq!(harness.executable_path(), Some(program.clone()));
    agent_launch::set(
        id,
        AgentLaunch {
            binary: Some(custom.clone()),
            ..Default::default()
        },
    );
    assert_eq!(harness.executable_path(), Some(custom.clone()));
    assert_eq!(reg::launch(agent).unwrap().0, custom);

    std::fs::write(dir.join("env"), "MODE=plain\n").unwrap();
    let error = reg::launch(agent).unwrap_err().to_string();
    assert!(error.contains("Listed's saved variables weren't moved"), "{error}");
    let legacy = reg::legacy_env(agent).unwrap().unwrap();
    assert_eq!(legacy.env.get("MODE").map(String::as_str), Some("plain"));
    assert!(!dir.join("env").exists());
    assert!(reg::launch(agent).is_err());
    reg::remove_legacy_env(agent).unwrap();
    assert_eq!(reg::launch(agent).unwrap().0, custom);
    assert!(reg::legacy_env(agent).unwrap().is_none());

    let locked = AgentLaunch {
        binary: Some(custom.clone()),
        unreadable: ["TOKEN".to_owned()].into(),
        ..Default::default()
    };
    agent_launch::set(id, locked.clone());
    let error = reg::launch(agent).unwrap_err().to_string();
    assert!(error.contains("TOKEN couldn't be read"), "{error}");

    let captured = AgentLaunch {
        binary: Some(custom.clone()),
        env: [("TOKEN".to_owned(), "old-agent-secret".to_owned())].into(),
        secrets: ["TOKEN".to_owned()].into(),
        ..Default::default()
    };
    agent_launch::set(id, captured.clone());
    assert!(reg::launch_with(agent, &captured, true).is_ok());
    agent_launch::set(id, AgentLaunch::default());
    let error = reg::launch_with(agent, &captured, true).unwrap_err().to_string();
    assert!(error.contains("settings changed while it was starting"), "{error}");
    agent_launch::set(id, AgentLaunch::default());
}
