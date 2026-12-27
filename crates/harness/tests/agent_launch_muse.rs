#![cfg(unix)]

use futures::StreamExt;
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{Mutex, MutexGuard, mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, MuseHarness, RunControls, TurnControl,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{AccessMode, AgentEvent, HarnessId, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
    muse_executable: Option<OsString>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Muse, AgentLaunch::default());
        unsafe {
            match &self.muse_executable {
                Some(value) => std::env::set_var("MUSE_EXECUTABLE", value),
                None => std::env::remove_var("MUSE_EXECUTABLE"),
            }
        }
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    let muse_executable = std::env::var_os("MUSE_EXECUTABLE");
    unsafe {
        std::env::set_var("MUSE_EXECUTABLE", fixture());
    }
    agent_launch::set(HarnessId::Muse, AgentLaunch::default());
    LaunchGuard {
        _lock: lock,
        muse_executable,
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/muse")
}

fn fixture() -> PathBuf {
    fixtures().join("fake-muse.py")
}

fn write_wrapper(dir: &Path) -> PathBuf {
    let wrapper = dir.join("muse-wrapper.py");
    let log = dir.join("invocations.jsonl");
    let log = serde_json::to_string(&log.to_string_lossy().as_ref()).unwrap();
    let fixture = serde_json::to_string(&fixture().to_string_lossy().as_ref()).unwrap();
    std::fs::write(
        &wrapper,
        format!(
            r#"#!/usr/bin/env python3
import json
import os
import sys

if '--disable-write' in sys.argv and os.environ.get('MUSE_FAKE_ACCOUNT_SCENARIO'):
    os.environ['MUSE_FAKE_SCENARIO'] = os.environ['MUSE_FAKE_ACCOUNT_SCENARIO']
if '--version' not in sys.argv:
    env = {{k: os.environ.get(k) for k in ('MUSE_LAUNCH_TEST', 'META_API_KEY', 'MUSE_NO_AUTO_UPDATE', 'XDG_CONFIG_HOME')}}
    with open({log}, 'a', encoding='utf-8') as output:
        output.write(json.dumps({{'argv': sys.argv[1:], 'env': env}}) + '\n')
os.execv(sys.executable, [sys.executable, {fixture}] + sys.argv[1:])
"#
        ),
    )
    .unwrap();
    let mut permissions = std::fs::metadata(&wrapper).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&wrapper, permissions).unwrap();
    wrapper
}

fn configured(wrapper: &Path, env: &[(&str, &str)]) -> AgentLaunch {
    AgentLaunch {
        binary: Some(wrapper.to_path_buf()),
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Default::default()
    }
}

fn harness() -> MuseHarness {
    MuseHarness::new().with_graces(Duration::from_millis(500), Duration::from_millis(500))
}

fn request(dir: &Path, env: BTreeMap<String, String>) -> RunRequest {
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    RunRequest {
        prompt: "Respond with the following text: fixture simple ok".into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: AccessMode::Supervised,
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        env,
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn controls() -> (RunControls, mpsc::Sender<zeron_harness::SteerMessage>) {
    let (steer, steering) = mpsc::channel(8);
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering,
            interrupt: CancellationToken::new(),
            request_input: Box::new(|_| {
                let (tx, rx) = oneshot::channel();
                let _ = tx.send(Vec::new());
                rx
            }),
            turn: TurnControl::default(),
        },
        steer,
    )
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

fn capture_logs() -> (tracing::subscriber::DefaultGuard, LogSink) {
    let sink = LogSink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    (tracing::subscriber::set_default(subscriber), sink)
}

fn write_scenario(path: &Path, frames: &[serde_json::Value]) {
    std::fs::write(
        path,
        frames
            .iter()
            .map(|frame| frame.to_string() + "\n")
            .collect::<String>(),
    )
    .unwrap();
}

fn remember_secret(wrapper: &Path, secret: &str, scenario: &Path) {
    let mut launch = configured(
        wrapper,
        &[
            ("MUSE_LAUNCH_TEST", secret),
            ("MUSE_FAKE_SCENARIO", &scenario.display().to_string()),
        ],
    );
    launch.secrets = BTreeSet::from(["MUSE_LAUNCH_TEST".to_string()]);
    agent_launch::set(HarnessId::Muse, launch);
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_in_a_failed_muse_sign_in_is_redacted_in_the_message() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let secret = "muse-login-secret-5678";
    let scenario = dir.path().join("login.ndjson");
    write_scenario(
        &scenario,
        &[
            serde_json::json!({"expect": "initialize", "bind": {"$ID:init": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:init", "result": {
                "schema": {"version": 1, "fingerprint": "sha256:fake"},
                "grantedCapabilities": []}}}),
            serde_json::json!({"expect": "account/loginStart", "bind": {"$ID:start": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:start", "result": {
                "verificationUrl": "https://example.com/device", "userCode": "ABCD"}}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "method": "account/loginCompleted",
                "params": {"outcome": "failed", "message": format!("key {secret} was rejected")}}}),
        ],
    );
    remember_secret(&wrapper, secret, &scenario);
    let (exe, launch) = MuseHarness::new().resolve_launch().unwrap();
    let login = zeron_harness::muse::account::start_device_login(&exe, &launch, &BTreeMap::new())
        .await
        .unwrap();
    let error = login.finish().await.unwrap_err();
    assert!(error.contains("[redacted]"), "{error}");
    assert!(!error.contains(secret), "{error}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_in_a_rejected_muse_model_change_is_redacted_in_logs_and_events() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let secret = "muse-model-secret-9012";
    let mut frames: Vec<serde_json::Value> =
        std::fs::read_to_string(fixtures().join("resume.ndjson"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
    let after_mode = frames
        .iter()
        .position(|frame| frame["emit"]["id"] == "$ID:mode")
        .unwrap()
        + 1;
    frames.splice(
        after_mode..after_mode,
        [
            serde_json::json!({"expect": "session/setModel", "bind": {"$ID:model": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:model", "error": {
                "code": -32000, "message": format!("token {secret} cannot use that model"),
                "data": {"kind": "invalidParams"}}}}),
        ],
    );
    let scenario = dir.path().join("model.ndjson");
    write_scenario(&scenario, &frames);
    remember_secret(&wrapper, secret, &scenario);
    let mut request = request(dir.path(), BTreeMap::new());
    request.resume = Some("old-session".into());
    request.model = Some("muse-other".into());
    let (logs_guard, logs) = capture_logs();
    let (run, steer) = controls();
    let mut stream = harness().run(request, run).await.unwrap();
    let mut errors = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), stream.next())
            .await
            .expect("turn timed out")
            .expect("stream ended before Done")
            .unwrap();
        match event {
            AgentEvent::Error { message } => errors.push(message),
            AgentEvent::Done { .. } => break,
            _ => {}
        }
    }
    drop(steer);
    tokio::time::timeout(Duration::from_secs(10), stream.for_each(|_| async {}))
        .await
        .expect("runtime did not shut down");
    drop(logs_guard);
    let logs = String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned();
    assert!(logs.contains("cannot use that model"), "{logs}");
    assert!(!logs.contains(secret), "{logs}");
    let kept = errors
        .iter()
        .find(|message| message.starts_with("Muse kept its model"))
        .expect("model error");
    assert!(kept.contains("[redacted]"), "{kept}");
    assert!(!kept.contains(secret), "{kept}");
}

/// A kept account's own root wins over the configured folder, which every other
/// start gets.
#[tokio::test(flavor = "current_thread")]
async fn a_muse_accounts_config_root_wins_over_the_configured_folder() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let custom = dir.path().join("custom-config");
    std::fs::create_dir_all(&custom).unwrap();
    let mut launch = configured(&wrapper, &[]);
    launch.options = BTreeMap::from([(
        agent_launch::CONFIG_DIR.key,
        custom.display().to_string().into(),
    )]);
    agent_launch::set(HarnessId::Muse, launch);

    for env in [
        BTreeMap::new(),
        BTreeMap::from([("XDG_CONFIG_HOME".to_string(), "/accounts/ada".to_string())]),
    ] {
        let (run_controls, _steer) = controls();
        let mut stream = harness()
            .run(request(dir.path(), env), run_controls)
            .await
            .unwrap();
        while stream.next().await.is_some() {}
    }

    let seen: Vec<String> = std::fs::read_to_string(dir.path().join("invocations.jsonl"))
        .unwrap()
        .lines()
        .filter_map(|line| {
            let line: serde_json::Value = serde_json::from_str(line).unwrap();
            line["env"]["XDG_CONFIG_HOME"].as_str().map(str::to_owned)
        })
        .collect();
    assert_eq!(seen, [custom.display().to_string(), "/accounts/ada".into()]);
}
