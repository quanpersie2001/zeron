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
    CancellationToken, Harness, HarnessError, MuseHarness, RunControls, TurnControl,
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
    env = {{k: os.environ.get(k) for k in ('MUSE_LAUNCH_TEST', 'META_API_KEY', 'MUSE_NO_AUTO_UPDATE')}}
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

fn invocations(dir: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(dir.join("invocations.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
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

async fn run_once(harness: &MuseHarness, request: RunRequest) {
    let (run, steer) = controls();
    let mut stream = harness.run(request, run).await.unwrap();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), stream.next())
            .await
            .expect("turn timed out")
            .expect("stream ended before Done")
            .unwrap();
        if matches!(event, AgentEvent::Done { .. }) {
            break;
        }
    }
    drop(steer);
    tokio::time::timeout(Duration::from_secs(10), stream.for_each(|_| async {}))
        .await
        .expect("runtime did not shut down");
}

#[tokio::test(flavor = "current_thread")]
async fn configured_binary_is_used_and_clearing_returns_to_the_environment_override() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(HarnessId::Muse, configured(&wrapper, &[]));
    assert_eq!(MuseHarness::new().resolve_executable().unwrap(), wrapper);
    assert_eq!(MuseHarness::new().executable_path(), Some(wrapper.clone()));
    agent_launch::set(HarnessId::Muse, AgentLaunch::default());
    assert_eq!(MuseHarness::new().resolve_executable().unwrap(), fixture());
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_binary_that_cannot_run_says_where_to_change_it() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-muse");
    agent_launch::set(HarnessId::Muse, configured(&missing, &[]));
    let harness = MuseHarness::new();
    assert!(!harness.installed());
    let message = match harness.resolve_executable().unwrap_err() {
        HarnessError::NotInstalled(message) => message,
        other => panic!("wrong error: {other:?}"),
    };
    assert_eq!(
        message,
        format!(
            "{} can't be run. Change it in Settings › Providers › Muse Code.",
            missing.display()
        )
    );
    assert!(harness.models().await.is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_a_session_and_zeron_and_run_env_win() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Muse,
        configured(
            &wrapper,
            &[
                ("MUSE_LAUNCH_TEST", "configured-value"),
                ("META_API_KEY", "configured-key"),
                ("MUSE_NO_AUTO_UPDATE", "0"),
            ],
        ),
    );
    let scenario = |extra: &[(&str, &str)]| {
        let mut env = BTreeMap::from([(
            "MUSE_FAKE_SCENARIO".to_string(),
            fixtures().join("simple.ndjson").display().to_string(),
        )]);
        for (k, v) in extra {
            env.insert(k.to_string(), v.to_string());
        }
        env
    };
    let harness = harness();
    run_once(&harness, request(dir.path(), scenario(&[]))).await;
    run_once(
        &harness,
        request(dir.path(), scenario(&[("MUSE_LAUNCH_TEST", "run-value")])),
    )
    .await;
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert_eq!(
        invocations[0]["argv"],
        serde_json::json!(["serve", "--trust-workspace"])
    );
    assert_eq!(
        invocations[0]["env"]["MUSE_LAUNCH_TEST"],
        "configured-value"
    );
    assert!(invocations[0]["env"]["META_API_KEY"].is_null());
    assert_eq!(invocations[0]["env"]["MUSE_NO_AUTO_UPDATE"], "1");
    assert_eq!(invocations[1]["env"]["MUSE_LAUNCH_TEST"], "run-value");
}

#[tokio::test(flavor = "current_thread")]
async fn read_only_hosts_get_configured_env_and_keep_their_limits() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Muse,
        configured(
            &wrapper,
            &[
                ("MUSE_LAUNCH_TEST", "configured-value"),
                ("META_API_KEY", "configured-key"),
            ],
        ),
    );
    let models = harness().models().await.unwrap();
    assert!(!models.is_empty());
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1);
    assert_eq!(
        invocations[0]["argv"],
        serde_json::json!([
            "serve",
            "--disable-shell",
            "--disable-write",
            "--no-session-log"
        ])
    );
    assert_eq!(
        invocations[0]["env"]["MUSE_LAUNCH_TEST"],
        "configured-value"
    );
    assert!(invocations[0]["env"]["META_API_KEY"].is_null());
    assert_eq!(invocations[0]["env"]["MUSE_NO_AUTO_UPDATE"], "1");
}

#[tokio::test(flavor = "current_thread")]
async fn configured_args_follow_a_session_host_s_own_and_never_reach_read_only_hosts() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Muse,
        AgentLaunch {
            args: vec!["--log-level".into(), "debug".into()],
            ..configured(&wrapper, &[])
        },
    );
    let harness = harness();
    let env = BTreeMap::from([(
        "MUSE_FAKE_SCENARIO".to_string(),
        fixtures().join("simple.ndjson").display().to_string(),
    )]);
    run_once(&harness, request(dir.path(), env)).await;
    assert!(!harness.models().await.unwrap().is_empty());
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2, "{invocations:?}");
    assert_eq!(
        invocations[0]["argv"],
        serde_json::json!(["serve", "--trust-workspace", "--log-level", "debug"])
    );
    assert_eq!(
        invocations[1]["argv"],
        serde_json::json!([
            "serve",
            "--disable-shell",
            "--disable-write",
            "--no-session-log"
        ])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_echoed_in_a_muse_failure_is_redacted() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let secret = "muse-secret-value-1234";
    let scenario = dir.path().join("failure.ndjson");
    let frames = [
        serde_json::json!({"expect": "initialize", "bind": {"$ID:init": ["id"]}}),
        serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:init", "result": {
            "schema": {"version": 1, "fingerprint": "sha256:fake"},
            "grantedCapabilities": []}}}),
        serde_json::json!({"expect": "account/read", "bind": {"$ID:account": ["id"]}}),
        serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:account", "error": {
            "code": -32000, "message": format!("token {secret} was refused")}}}),
    ];
    std::fs::write(
        &scenario,
        frames
            .iter()
            .map(|frame| frame.to_string() + "\n")
            .collect::<String>(),
    )
    .unwrap();
    let mut launch = configured(
        &wrapper,
        &[
            ("MUSE_LAUNCH_TEST", secret),
            ("MUSE_FAKE_SCENARIO", &scenario.display().to_string()),
        ],
    );
    launch.secrets = BTreeSet::from(["MUSE_LAUNCH_TEST".to_string()]);
    agent_launch::set(HarnessId::Muse, launch);
    let (exe, launch) = MuseHarness::new().resolve_launch().unwrap();
    let error = zeron_harness::muse::account::read(&exe, &launch, &BTreeMap::new())
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("[redacted]"), "{error}");
    assert!(!error.contains(secret), "{error}");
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
async fn a_muse_failure_is_redacted_once() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let scenario = dir.path().join("failure.ndjson");
    write_scenario(
        &scenario,
        &[
            serde_json::json!({"expect": "initialize", "bind": {"$ID:init": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:init", "result": {
                "schema": {"version": 1, "fingerprint": "sha256:fake"},
                "grantedCapabilities": []}}}),
            serde_json::json!({"expect": "account/read", "bind": {"$ID:account": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:account", "error": {
                "code": -32000, "message": "token redacted was refused"}}}),
        ],
    );
    remember_secret(&wrapper, "redacted", &scenario);
    let (exe, launch) = MuseHarness::new().resolve_launch().unwrap();
    let error = zeron_harness::muse::account::read(&exe, &launch, &BTreeMap::new())
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("token [redacted] was refused"), "{error}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_in_a_failed_muse_sign_in_is_redacted_in_logs_and_the_message() {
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
    let (logs_guard, logs) = capture_logs();
    let login = zeron_harness::muse::account::start_device_login(&exe, &launch, &BTreeMap::new())
        .await
        .unwrap();
    let error = login.finish().await.unwrap_err();
    drop(logs_guard);
    let logs = String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned();
    assert!(logs.contains("Muse sign-in completed"), "{logs}");
    assert!(logs.contains("[redacted]"), "{logs}");
    assert!(!logs.contains(secret), "{logs}");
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

fn write_frames(path: &Path, frames: &[serde_json::Value]) {
    std::fs::write(
        path,
        frames
            .iter()
            .map(|frame| frame.to_string() + "\n")
            .collect::<String>(),
    )
    .unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_signed_out_session_checks_its_account_with_the_settings_it_started_with() {
    let _guard = launch_guard().await;
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let first_wrapper = write_wrapper(first.path());
    let second_wrapper = write_wrapper(second.path());
    let session = first.path().join("session.ndjson");
    write_frames(
        &session,
        &[
            serde_json::json!({"expect": "initialize", "bind": {"$ID:init": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:init", "result": {
                "schema": {"version": 1, "fingerprint": "sha256:fake"},
                "grantedCapabilities": ["sessionMcp"]}}}),
            serde_json::json!({"expect": "session/start", "bind": {"$SESSION": ["params", "sessionId"], "$ID:start": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:start", "result": {"session": {
                "sessionId": "$SESSION", "modelId": "muse-spark-1.2", "status": "idle"}}}}),
            serde_json::json!({"expect": "turn/start", "bind": {"$TURN1": ["params", "commandId"], "$ID:turn": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:turn", "result": {
                "commandId": "$TURN1", "status": "accepted", "turnId": "$TURN1",
                "startedNewTurn": true, "disposition": "started"}}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "method": "turn/completed", "params": {
                "sessionId": "$SESSION", "turnId": "$TURN1", "terminal": "failed",
                "error": {"message": "Not logged in"}}}}),
        ],
    );
    let account = first.path().join("account.ndjson");
    write_frames(
        &account,
        &[
            serde_json::json!({"expect": "initialize", "bind": {"$ID:init": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:init", "result": {
                "schema": {"version": 1, "fingerprint": "sha256:fake"},
                "grantedCapabilities": []}}}),
            serde_json::json!({"expect": "account/read", "bind": {"$ID:account": ["id"]}}),
            serde_json::json!({"emit": {"jsonrpc": "2.0", "id": "$ID:account", "result": {"state": "loggedOut"}}}),
        ],
    );
    agent_launch::set(
        HarnessId::Muse,
        configured(&first_wrapper, &[("MUSE_LAUNCH_TEST", "first-value")]),
    );
    let env = BTreeMap::from([
        (
            "MUSE_FAKE_SCENARIO".to_string(),
            session.display().to_string(),
        ),
        (
            "MUSE_FAKE_ACCOUNT_SCENARIO".to_string(),
            account.display().to_string(),
        ),
    ]);
    let (run, steer) = controls();
    let mut stream = harness().run(request(first.path(), env), run).await.unwrap();
    let mut launch = configured(&second_wrapper, &[("MUSE_LAUNCH_TEST", "second-secret")]);
    launch.secrets = BTreeSet::from(["MUSE_LAUNCH_TEST".to_string()]);
    agent_launch::set(HarnessId::Muse, launch);
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), stream.next())
            .await
            .expect("turn timed out")
            .expect("stream ended before Done")
            .unwrap();
        if matches!(event, AgentEvent::Done { .. }) {
            break;
        }
    }
    drop(steer);
    tokio::time::timeout(Duration::from_secs(10), stream.for_each(|_| async {}))
        .await
        .expect("runtime did not shut down");
    let started = invocations(first.path());
    assert_eq!(started.len(), 2, "{started:?}");
    assert!(started[1]["argv"].to_string().contains("--disable-write"));
    for invocation in &started {
        assert_eq!(invocation["env"]["MUSE_LAUNCH_TEST"], "first-value");
    }
    assert!(invocations(second.path()).is_empty());
}
