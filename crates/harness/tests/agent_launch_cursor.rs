#![cfg(unix)]

use futures::StreamExt;
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{Mutex, MutexGuard, mpsc, oneshot};
use zeron_harness::{
    CancellationToken, CursorHarness, Harness, RunControls,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Cursor, AgentLaunch::default());
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    agent_launch::set(HarnessId::Cursor, AgentLaunch::default());
    LaunchGuard { _lock: lock }
}

fn write_shim(dir: &Path, body: &str) -> PathBuf {
    let shim = dir.join("cursor-shim.sh");
    let log = dir.join("invocations.log");
    std::fs::write(
        &shim,
        format!(
            "#!/bin/sh\nprintf '%s|%s|%s|%s\\n' \"$1\" \"${{CURSOR_LAUNCH_TEST-}}\" \"${{CURSOR_RUN_TEST-}}\" \"${{ZERON_CURSOR_STATE_DIR-}}\" >> '{}'\nif [ \"$1\" = \"models\" ]; then\n  printf '%s\\n' '{{\"ev\":\"models\",\"items\":[{{\"id\":\"auto\",\"displayName\":\"Auto\"}}]}}'\n  exit 0\nfi\nread -r first || exit 1\n{body}\n",
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    shim
}

fn invocations(dir: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(dir.join("invocations.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| line.split('|').map(str::to_owned).collect())
        .collect()
}

fn with_env(env: &[(&str, &str)], secrets: &[&str]) -> AgentLaunch {
    AgentLaunch {
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        secrets: secrets.iter().map(|name| name.to_string()).collect(),
        ..Default::default()
    }
}

fn request(env: BTreeMap<String, String>) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: "hi".into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: String::new(),
        sandbox: SandboxLevel::DangerFullAccess,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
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
            turn: Default::default(),
        },
        steer,
    )
}

async fn run_to_done(harness: &CursorHarness, request: RunRequest) -> AgentEvent {
    let (controls, _steer) = controls();
    let mut stream = harness.run(request, controls).await.expect("run starts");
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            if matches!(event, AgentEvent::Done { .. }) {
                return event;
            }
        }
        panic!("stream ended before Done");
    })
    .await
    .expect("run finished in time")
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

#[tokio::test(flavor = "current_thread")]
async fn a_secret_on_the_shim_stderr_is_redacted_in_the_debug_log() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let secret = "cursor-debug-secret-0123456789";
    let shim = write_shim(dir.path(), &format!("echo 'token {secret} refused' >&2\nexit 3"));
    agent_launch::set(
        HarnessId::Cursor,
        with_env(&[("CURSOR_DEBUG_TEST", secret)], &["CURSOR_DEBUG_TEST"]),
    );
    let harness = CursorHarness::new().with_executable(shim);
    let (logs_guard, logs) = capture_logs();
    let done = run_to_done(&harness, request(BTreeMap::new())).await;
    drop(logs_guard);
    let AgentEvent::Done {
        status: DoneStatus::Errored,
        error: Some(error),
        ..
    } = done
    else {
        panic!("expected an errored turn, got {done:?}");
    };
    assert!(!error.contains(secret), "{error}");
    let logs = String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned();
    assert!(logs.contains("stderr: token [redacted] refused"), "{logs}");
    assert!(!logs.contains(secret), "{logs}");
}

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_a_run_and_the_run_env_wins() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let shim = write_shim(
        dir.path(),
        "printf '%s\\n' '{\"ev\":\"ready\",\"agentId\":\"agent-1\",\"model\":\"auto\"}' '{\"ev\":\"turn\",\"status\":\"finished\"}'\nread -r next || exit 0",
    );
    agent_launch::set(
        HarnessId::Cursor,
        with_env(
            &[("CURSOR_LAUNCH_TEST", "configured"), ("CURSOR_RUN_TEST", "configured")],
            &[],
        ),
    );
    let harness = CursorHarness::new().with_executable(shim);
    let env = BTreeMap::from([("CURSOR_RUN_TEST".to_string(), "run".to_string())]);
    let done = run_to_done(&harness, request(env)).await;
    assert!(
        matches!(done, AgentEvent::Done { status: DoneStatus::Completed, .. }),
        "{done:?}"
    );
    let invocations = invocations(dir.path());
    let models = invocations.iter().find(|line| line[0] == "models").unwrap();
    assert_eq!(models[1..3], ["configured", "configured"]);
    let run = invocations.iter().find(|line| line[0].is_empty()).unwrap();
    assert_eq!(run[1..3], ["configured", "run"]);
}

#[tokio::test(flavor = "current_thread")]
async fn catalog_env_wins_over_configured_env_in_model_discovery() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let shim = write_shim(dir.path(), "exit 1");
    agent_launch::set(
        HarnessId::Cursor,
        with_env(
            &[("CURSOR_LAUNCH_TEST", "configured"), ("CURSOR_RUN_TEST", "configured")],
            &[],
        ),
    );
    zeron_harness::catalog_env::set(
        HarnessId::Cursor,
        BTreeMap::from([("CURSOR_RUN_TEST".to_string(), "catalog".to_string())]),
    );
    let harness = CursorHarness::new().with_executable(shim);
    let models = harness.model_catalog(true).await;
    zeron_harness::catalog_env::set(HarnessId::Cursor, BTreeMap::new());
    assert!(models.is_ok(), "{models:?}");
    assert_eq!(
        invocations(dir.path()),
        [["models", "configured", "catalog", ""]]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_login_command_gets_the_configured_env() {
    let _guard = launch_guard().await;
    agent_launch::set(
        HarnessId::Cursor,
        with_env(&[("CURSOR_LAUNCH_TEST", "configured")], &[]),
    );
    let dir = tempfile::tempdir().unwrap();
    let shim = write_shim(dir.path(), "exit 0");
    let previous = std::env::var_os("CURSOR_SDK_SHIM_EXECUTABLE");
    unsafe {
        std::env::set_var("CURSOR_SDK_SHIM_EXECUTABLE", &shim);
    }
    let command = zeron_harness::cursor::login_command(&dir.path().join("auth.json")).await;
    unsafe {
        match previous {
            Some(value) => std::env::set_var("CURSOR_SDK_SHIM_EXECUTABLE", value),
            None => std::env::remove_var("CURSOR_SDK_SHIM_EXECUTABLE"),
        }
    }
    let command = command.unwrap();
    let env: BTreeMap<_, _> = command.as_std().get_envs().collect();
    assert_eq!(
        env.get(std::ffi::OsStr::new("CURSOR_LAUNCH_TEST")),
        Some(&Some(std::ffi::OsStr::new("configured")))
    );
    assert_eq!(
        env.get(std::ffi::OsStr::new("CLAUDE_CODE_ENTRYPOINT")),
        Some(&Some(std::ffi::OsStr::new("zeron")))
    );
    assert_eq!(
        env.get(std::ffi::OsStr::new("CLAUDECODE")),
        Some(&None),
        "login does not remove a parent's nested-agent marker"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_model_cache_follows_the_configured_env() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let harness = CursorHarness::new().with_executable(write_shim(dir.path(), "exit 0"));
    let before = harness.model_context().unwrap().unwrap().hash;
    agent_launch::set(
        HarnessId::Cursor,
        with_env(&[("CURSOR_LAUNCH_TEST", "configured")], &[]),
    );
    let after = harness.model_context().unwrap().unwrap().hash;
    assert_ne!(before, after);
}
