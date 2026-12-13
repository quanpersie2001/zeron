use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use zeron_harness::agent_launch::{self, AgentLaunch};
use zeron_harness::{AcpHarness, acp_registry as reg};
use zeron_proto::{HarnessId, RegistryAgent};

static ROOT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn env_launch(plain: &[(&str, &str)], secret: &[(&str, &str)]) -> AgentLaunch {
    AgentLaunch {
        env: plain
            .iter()
            .chain(secret)
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect::<BTreeMap<_, _>>(),
        secrets: secret.iter().map(|(name, _)| (*name).to_owned()).collect::<BTreeSet<_>>(),
        ..Default::default()
    }
}

fn executable(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[tokio::test]
async fn registry_launches_read_the_launch_table_and_its_secrets_are_redacted() {
    let _root = ROOT.lock().await;
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("\"{}\"", std::env::current_exe().unwrap().display());
    let record = reg::add_own("Test env", &command).unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let id = HarnessId::Registry(agent);
    assert!(reg::launch(agent).unwrap().2.is_empty());
    assert!(!root.path().join(&record.id).join("env").exists());

    let value = r#"demo\path'with"quotes"#;
    agent_launch::set(id, env_launch(&[("MODE", "plain")], &[("TOKEN", value)]));
    AcpHarness::registry(agent, &record.name);
    assert_eq!(agent_launch::redact(value), "[redacted]");
    assert_eq!(agent_launch::redact("plain"), "plain");
    let escaped = serde_json::to_string(value).unwrap();
    assert_eq!(agent_launch::redact(&escaped), "\"[redacted]\"");
    assert_eq!(
        agent_launch::redact(r#"input: `demo\\path'with"quotes`"#),
        "input: `[redacted]`"
    );
    assert_eq!(
        reg::launch(agent).unwrap().2,
        [
            ("MODE".to_owned(), "plain".to_owned()),
            ("TOKEN".to_owned(), value.to_owned())
        ]
    );
    #[cfg(unix)]
    {
        let script = root.path().join("adapter");
        std::fs::write(
            &script,
            r#"read -r request
printf '%s\n' '{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"failed: example-error-value"}}'
"#,
        )
        .unwrap();
        let command = format!("/bin/sh \"{}\"", script.display());
        let fake = reg::add_own("Error fixture", &command).unwrap();
        let fake_agent = RegistryAgent::new(&fake.id).unwrap();
        agent_launch::set(
            HarnessId::Registry(fake_agent),
            env_launch(&[], &[("SAMPLE", "example-error-value")]),
        );
        let harness = AcpHarness::registry(fake_agent, &fake.name);
        let error = harness
            .registry_sign_in_state()
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("failed: [redacted]"), "{error}");
        agent_launch::set(HarnessId::Registry(fake_agent), AgentLaunch::default());
    }
    agent_launch::set(id, AgentLaunch::default());
    assert!(reg::launch(agent).unwrap().2.is_empty());
}

#[test]
fn an_executable_override_keeps_the_distribution_arguments_and_environment() {
    let _root = ROOT.blocking_lock();
    let root = tempfile::tempdir().unwrap();
    let agents = root.path().join("agents");
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", &agents) };
    let installed = executable(root.path(), "installed.js");
    let replacement = executable(root.path(), "replacement");
    std::fs::create_dir_all(agents.join("override-test")).unwrap();
    std::fs::write(
        agents.join("override-test/agent.json"),
        serde_json::json!({
            "id": "override-test", "name": "Override Test", "version": "1.0.0", "kind": "npx",
            "program": installed, "args": ["--acp"],
            "env": {"MODE": "record", "RECORD_ONLY": "kept"}
        })
        .to_string(),
    )
    .unwrap();
    let agent = RegistryAgent::new("override-test").unwrap();
    let id = HarnessId::Registry(agent);
    agent_launch::set(
        id,
        AgentLaunch {
            binary: Some(replacement.clone()),
            ..env_launch(&[("MODE", "user")], &[])
        },
    );
    let (program, args, env) = reg::launch(agent).unwrap();
    assert_eq!(program, replacement);
    assert_eq!(args, ["--acp"]);
    assert_eq!(
        env,
        [
            ("MODE".to_owned(), "user".to_owned()),
            ("RECORD_ONLY".to_owned(), "kept".to_owned())
        ]
    );
    assert!(reg::installed(agent));

    let missing = root.path().join("missing");
    agent_launch::set(
        id,
        AgentLaunch {
            binary: Some(missing.clone()),
            ..Default::default()
        },
    );
    assert!(!reg::installed(agent));
    let error = reg::launch(agent).unwrap_err().to_string();
    assert!(
        error.contains(&format!(
            "{} can't be run. Change it in Settings › Providers › Override Test.",
            missing.display()
        )),
        "{error}"
    );

    let own = reg::add_own("Own args", &format!("\"{}\" --acp", installed.display())).unwrap();
    let own_agent = RegistryAgent::new(&own.id).unwrap();
    agent_launch::set(
        HarnessId::Registry(own_agent),
        AgentLaunch {
            binary: Some(replacement.clone()),
            args: vec!["--model".into(), "big one".into()],
            ..Default::default()
        },
    );
    let (program, args, _) = reg::launch(own_agent).unwrap();
    assert_eq!(program, replacement);
    assert_eq!(args, ["--acp", "--model", "big one"]);
    agent_launch::set(HarnessId::Registry(own_agent), AgentLaunch::default());
    let (program, args, _) = reg::launch(own_agent).unwrap();
    assert_eq!(program, installed);
    assert_eq!(args, ["--acp"]);
    agent_launch::set(id, AgentLaunch::default());
}
