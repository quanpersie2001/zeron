use zeron_harness::acp_registry as reg;
use zeron_proto::RegistryAgent;

#[test]
fn a_repeated_or_left_out_stored_variable_is_logged_once_and_the_last_one_is_used() {
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("\"{}\"", std::env::current_exe().unwrap().display());
    let record = reg::add_own("Logged once", &command).unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let dir = root.path().join(&record.id);
    std::fs::write(dir.join("env"), "MODE=first-value\nMODE=last-value\nZERON_X=1\n").unwrap();
    let stored = dir.join("agent.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&stored).unwrap()).unwrap();
    json["env"] = serde_json::json!({ "PATH": "/tmp/record-path" });
    std::fs::write(&stored, serde_json::to_vec(&json).unwrap()).unwrap();

    let sink = LogSink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let env = tracing::subscriber::with_default(subscriber, || {
        reg::legacy_env(agent).unwrap();
        reg::launch(agent).unwrap();
        reg::launch(agent).unwrap();
        reg::legacy_env(agent).unwrap().unwrap().env
    });
    assert_eq!(env.into_iter().collect::<Vec<_>>(), [("MODE".to_owned(), "last-value".to_owned())]);
    let logs = String::from_utf8_lossy(&sink.0.lock().unwrap()).into_owned();
    for line in [
        "a stored agent variable is repeated; the last one is used",
        "a stored agent variable was left out",
        "a registry agent variable was left out",
    ] {
        assert_eq!(logs.matches(line).count(), 1, "{line}: {logs}");
    }
    assert!(logs.contains("name=\"MODE\""), "{logs}");
    assert!(!logs.contains("-value"), "{logs}");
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
