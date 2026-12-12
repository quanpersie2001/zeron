use zeron_harness::{AcpHarness, acp_registry as reg, agent_launch};
use zeron_proto::{HarnessId, RegistryAgent};

#[tokio::test]
async fn registry_secrets_are_ready_before_launch_and_survive_environment_edits() {
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("\"{}\"", std::env::current_exe().unwrap().display());
    let record = reg::add_own("Test env", &command, "MODE=plain").unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let file = root.path().join(&record.id).join("env");
    assert_eq!(reg::user_env_text(agent).unwrap(), "MODE=plain\n");
    let value = r#"demo\path'with"quotes"#;
    std::fs::write(&file, format!("MODE=plain\nsecret TOKEN={value}\n")).unwrap();
    AcpHarness::registry(agent, &record.name);
    let launch = agent_launch::get(HarnessId::Registry(agent));
    assert!(launch.secrets.contains("TOKEN"));
    assert_eq!(agent_launch::redact(value), "[redacted]");
    assert_eq!(agent_launch::redact("plain"), "plain");
    let escaped = serde_json::to_string(value).unwrap();
    assert_eq!(agent_launch::redact(&escaped), "\"[redacted]\"");
    assert_eq!(
        agent_launch::redact(r#"input: `demo\\path'with"quotes`"#),
        "input: `[redacted]`"
    );
    assert_eq!(
        reg::user_env_text(agent).unwrap(),
        "MODE=plain\nsecret TOKEN\n"
    );
    assert!(reg::set_user_env(agent, "secret MODE").is_err());
    assert_eq!(
        reg::set_user_env(agent, "MODE=other\nsecret TOKEN").unwrap(),
        "MODE=other\nsecret TOKEN\n"
    );
    assert!(
        reg::launch(agent)
            .unwrap()
            .2
            .iter()
            .any(|(k, v)| k == "TOKEN" && v == value)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    reg::set_user_key(agent, "OTHER", "another-test-value").unwrap();
    assert_eq!(
        reg::user_env_text(agent).unwrap(),
        "MODE=other\nsecret OTHER\nsecret TOKEN\n"
    );
    let masked = reg::set_user_env(agent, "secret TOKEN=updated-test-value").unwrap();
    assert_eq!(masked, "secret TOKEN\n");
    assert_eq!(agent_launch::redact("updated-test-value"), "[redacted]");
    assert_eq!(agent_launch::redact(value), "[redacted]");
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
        let fake = reg::add_own(
            "Error fixture",
            &command,
            "secret SAMPLE=example-error-value",
        )
        .unwrap();
        let id = RegistryAgent::new(&fake.id).unwrap();
        let harness = AcpHarness::registry(id, &fake.name);
        let error = harness
            .registry_sign_in_state()
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("failed: [redacted]"));
    }
    reg::set_user_env(agent, "").unwrap();
    assert!(reg::launch(agent).unwrap().2.is_empty());
    std::fs::write(file, "invalid").unwrap();
    assert!(reg::user_env_text(agent).is_err());
}
