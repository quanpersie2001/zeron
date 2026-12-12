#![cfg(unix)]

use futures::StreamExt;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{Mutex, MutexGuard, mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, PiHarness, RunControls, SteerMessage,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{AgentEvent, HarnessId, McpServer, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
    pi_executable: Option<OsString>,
    no_login_shell: Option<OsString>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Pi, AgentLaunch::default());
        unsafe {
            match &self.pi_executable {
                Some(value) => std::env::set_var("PI_EXECUTABLE", value),
                None => std::env::remove_var("PI_EXECUTABLE"),
            }
            match &self.no_login_shell {
                Some(value) => std::env::set_var("ZERON_NO_LOGIN_SHELL", value),
                None => std::env::remove_var("ZERON_NO_LOGIN_SHELL"),
            }
        }
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    let pi_executable = std::env::var_os("PI_EXECUTABLE");
    let no_login_shell = std::env::var_os("ZERON_NO_LOGIN_SHELL");
    unsafe {
        std::env::set_var("PI_EXECUTABLE", fixture());
        std::env::set_var("ZERON_NO_LOGIN_SHELL", "1");
    }
    agent_launch::set(HarnessId::Pi, AgentLaunch::default());
    LaunchGuard {
        _lock: lock,
        pi_executable,
        no_login_shell,
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-pi-rpc.py")
}

fn write_wrapper(dir: &Path) -> PathBuf {
    let wrapper = dir.join("pi-wrapper.py");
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

if '--version' not in sys.argv:
    value = os.environ.get('PI_LAUNCH_TEST')
    state = 'run' if value == 'run-value' else 'configured' if value == 'configured-value' else 'missing'
    with open({log}, 'a', encoding='utf-8') as output:
        output.write(json.dumps({{'argv': sys.argv[1:], 'env_state': state}}) + '\n')
    delay = os.environ.get('PI_PROBE_DELAY')
    if delay:
        import time
        time.sleep(float(delay))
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

fn harness(dir: &Path) -> PiHarness {
    PiHarness::new()
        .with_agent_dir(dir.join("agent"))
        .with_session_store(dir.join("index"))
        .with_graces(Duration::from_millis(100), Duration::from_millis(100))
}

fn request(cwd: &Path, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: cwd.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (tx, rx) = mpsc::channel(8);
    let token = CancellationToken::new();
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering: rx,
            interrupt: token.clone(),
            request_input: Box::new(|_| {
                let (tx, rx) = oneshot::channel();
                let _ = tx.send(vec![]);
                rx
            }),
            turn: Default::default(),
        },
        tx,
        token,
    )
}

async fn collect(harness: &PiHarness, request: RunRequest) -> Vec<AgentEvent> {
    let (controls, tx, _) = controls();
    drop(tx);
    let stream = harness.run(request, controls).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
        .await
        .unwrap()
}

fn configured(wrapper: &Path) -> AgentLaunch {
    AgentLaunch {
        binary: Some(wrapper.to_path_buf()),
        ..Default::default()
    }
}

#[tokio::test(flavor = "current_thread")]
async fn configured_binary_is_used_and_clearing_returns_to_the_environment_override() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(HarnessId::Pi, configured(&wrapper));
    assert_eq!(PiHarness::new().resolve_executable().unwrap(), wrapper);
    agent_launch::set(HarnessId::Pi, AgentLaunch::default());
    assert_eq!(PiHarness::new().resolve_executable().unwrap(), fixture());
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_binary_that_cannot_run_says_where_to_change_it() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-pi");
    agent_launch::set(HarnessId::Pi, configured(&missing));
    let error = PiHarness::new().resolve_executable().unwrap_err();
    let message = match error {
        zeron_harness::HarnessError::NotInstalled(message) => message,
        other => panic!("wrong error: {other:?}"),
    };
    assert_eq!(
        message,
        format!(
            "{} can't be run. Change it in Settings › Providers › Pi.",
            missing.display()
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn configured_args_follow_zeron_arguments() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let mut launch = configured(&wrapper);
    launch.args = vec!["--probe-flag".into(), "probe-value".into()];
    agent_launch::set(HarnessId::Pi, launch);
    let mut run = request(dir.path(), "hello");
    run.system_instructions = Some("zeron instructions".into());
    run.mcp = Some(McpServer {
        name: "zeron".into(),
        command: "zeron".into(),
        args: vec![],
        env: Default::default(),
        http: None,
    });
    collect(&harness(dir.path()), run).await;
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1);
    let argv: Vec<String> = serde_json::from_value(invocations[0]["argv"].clone()).unwrap();
    assert_eq!(argv[..3], ["--mode", "rpc", "--no-themes"]);
    let system = argv
        .iter()
        .position(|arg| arg == "--append-system-prompt")
        .unwrap();
    let extension = argv.iter().position(|arg| arg == "--extension").unwrap();
    let probe = argv.iter().position(|arg| arg == "--probe-flag").unwrap();
    assert!(system < extension);
    assert!(extension < probe);
    assert_eq!(argv[probe + 1], "probe-value");
}

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_a_run_and_request_env_wins() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let mut launch = configured(&wrapper);
    launch.env = BTreeMap::from([("PI_LAUNCH_TEST".into(), "configured-value".into())]);
    agent_launch::set(HarnessId::Pi, launch);
    let harness = harness(dir.path());
    collect(&harness, request(dir.path(), "first")).await;
    let mut overridden = request(dir.path(), "second");
    overridden
        .env
        .insert("PI_LAUNCH_TEST".into(), "run-value".into());
    collect(&harness, overridden).await;
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert!(invocations[0]["env_state"] == "configured");
    assert!(invocations[1]["env_state"] == "run");
}

#[tokio::test(flavor = "current_thread")]
async fn discovery_receives_configured_args_and_env() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let mut launch = configured(&wrapper);
    launch.args = vec!["--probe-flag".into(), "probe-value".into()];
    launch.env = BTreeMap::from([("PI_LAUNCH_TEST".into(), "configured-value".into())]);
    agent_launch::set(HarnessId::Pi, launch);
    harness(dir.path()).commands_for(dir.path()).await.unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1);
    let argv: Vec<String> = serde_json::from_value(invocations[0]["argv"].clone()).unwrap();
    assert_eq!(
        argv,
        [
            "--mode",
            "rpc",
            "--no-themes",
            "--no-session",
            "--probe-flag",
            "probe-value"
        ]
    );
    assert!(invocations[0]["env_state"] == "configured");
}

#[tokio::test(flavor = "current_thread")]
async fn overlapping_command_discovery_is_shared_only_until_the_launch_changes() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(HarnessId::Pi, configured(&wrapper));
    let harness = harness(dir.path());
    let (first, second) = tokio::join!(
        harness.commands_for(dir.path()),
        harness.commands_for(dir.path())
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(invocations(dir.path()).len(), 1);

    let mut slow = configured(&wrapper);
    slow.env = BTreeMap::from([
        ("PI_LAUNCH_TEST".into(), "configured-value".into()),
        ("PI_PROBE_DELAY".into(), "3".into()),
    ]);
    agent_launch::set(HarnessId::Pi, slow);
    let overlapping = async {
        for _ in 0..150 {
            if invocations(dir.path()).len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(invocations(dir.path()).len(), 2);
        agent_launch::set(HarnessId::Pi, configured(&wrapper));
        harness.commands_for(dir.path()).await
    };
    let (first, second) = tokio::join!(harness.commands_for(dir.path()), overlapping);
    first.unwrap();
    second.unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 3);
    assert!(invocations[1]["env_state"] == "configured");
    assert!(invocations[2]["env_state"] == "missing");
}
