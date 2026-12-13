use zeron_harness::{acp_registry as reg, agent_launch};
use zeron_proto::{HarnessId, RegistryAgent};

#[test]
fn registry_variables_refuse_reserved_names_and_stored_ones_are_left_out() {
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("\"{}\"", std::env::current_exe().unwrap().display());
    for name in ["PATH", "HOME", "ZERON_X", "path"] {
        let error = reg::add_own("Reserved env", &command, &format!("{name}=/tmp/x"))
            .unwrap_err()
            .to_string();
        assert!(error.contains(&format!("Zeron sets {name} itself")), "{error}");
    }
    assert!(!root.path().join("own.reserved-env").exists());

    let record = reg::add_own("Reserved env", &command, "MODE=plain").unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    for name in ["PATH", "HOME", "ZERON_X"] {
        for text in [format!("{name}=/tmp/x"), format!("secret {name}=hidden-test-value")] {
            let error = reg::set_user_env(agent, &text).unwrap_err().to_string();
            assert!(error.contains(&format!("Zeron sets {name} itself")), "{error}");
        }
        let error = reg::set_user_key(agent, name, "hidden-test-value")
            .unwrap_err()
            .to_string();
        assert_eq!(error, format!("adapter install failed: Zeron sets {name} itself"));
    }
    assert!(
        reg::set_user_env(agent, "MODE=one\nMODE=two")
            .unwrap_err()
            .to_string()
            .contains("line 2: duplicate variable")
    );
    assert_eq!(reg::user_env_text(agent).unwrap(), "MODE=plain\n");

    std::fs::write(
        root.path().join(&record.id).join("env"),
        "PATH=/tmp/evil\nsecret HOME=/tmp/home\nZERON_X=1\nMODE=plain\n",
    )
    .unwrap();
    let (_, _, env) = reg::launch(agent).unwrap();
    assert_eq!(env, [("MODE".to_owned(), "plain".to_owned())]);
    let table = agent_launch::get(HarnessId::Registry(agent));
    assert_eq!(table.env.keys().collect::<Vec<_>>(), ["MODE"]);
    assert!(table.secrets.is_empty());
    assert_eq!(reg::user_env_text(agent).unwrap(), "MODE=plain\n");

    let stored = root.path().join(&record.id).join("agent.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&stored).unwrap()).unwrap();
    json["env"] = serde_json::json!({
        "PATH": "/tmp/record-path",
        "node_options": "--require=/tmp/record-hook",
        "RECORD_MODE": "kept",
        "PASTED=pasted-test-value": "x",
    });
    std::fs::write(&stored, serde_json::to_vec(&json).unwrap()).unwrap();
    let sink = LogSink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let (_, _, env) = tracing::subscriber::with_default(subscriber, || reg::launch(agent).unwrap());
    assert_eq!(
        env,
        [
            ("MODE".to_owned(), "plain".to_owned()),
            ("RECORD_MODE".to_owned(), "kept".to_owned()),
        ]
    );
    let logs = String::from_utf8_lossy(&sink.0.lock().unwrap()).into_owned();
    assert!(logs.contains("PATH") && logs.contains("node_options"), "{logs}");
    assert!(!logs.contains("/tmp/record-"), "{logs}");
    assert!(logs.contains("PASTED") && !logs.contains("pasted-test-value"), "{logs}");
}

#[derive(Clone, Default)]
struct LogSink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogSink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
