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
    AcpHarness, CancellationToken, Harness, HarnessError, RunControls,
    acp::SignInOptions,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
    fx_executable: Option<OsString>,
    no_login_shell: Option<OsString>,
    claude_marker: Option<OsString>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Fx, AgentLaunch::default());
        unsafe {
            match &self.fx_executable {
                Some(value) => std::env::set_var("FX_EXECUTABLE", value),
                None => std::env::remove_var("FX_EXECUTABLE"),
            }
            match &self.no_login_shell {
                Some(value) => std::env::set_var("ZERON_NO_LOGIN_SHELL", value),
                None => std::env::remove_var("ZERON_NO_LOGIN_SHELL"),
            }
            match &self.claude_marker {
                Some(value) => std::env::set_var("CLAUDECODE", value),
                None => std::env::remove_var("CLAUDECODE"),
            }
        }
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    let fx_executable = std::env::var_os("FX_EXECUTABLE");
    let no_login_shell = std::env::var_os("ZERON_NO_LOGIN_SHELL");
    let claude_marker = std::env::var_os("CLAUDECODE");
    unsafe {
        std::env::set_var("FX_EXECUTABLE", fixture());
        std::env::set_var("ZERON_NO_LOGIN_SHELL", "1");
    }
    agent_launch::set(HarnessId::Fx, AgentLaunch::default());
    LaunchGuard {
        _lock: lock,
        fx_executable,
        no_login_shell,
        claude_marker,
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-fx.py")
}

fn write_wrapper(dir: &Path) -> PathBuf {
    let wrapper = dir.join("fx-wrapper.py");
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

value = os.environ.get('FX_LAUNCH_TEST')
state = {{'configured-value': 'configured', 'run-value': 'run', 'sign-in-value': 'sign-in'}}.get(value, 'missing')
with open({log}, 'a', encoding='utf-8') as output:
    payload = {{
        'argv': sys.argv[1:],
        'env_state': state,
        'claude_marker': os.environ.get('CLAUDECODE'),
        'entrypoint': os.environ.get('CLAUDE_CODE_ENTRYPOINT'),
    }}
    output.write(json.dumps(payload) + '\n')
failure = os.environ.get('FX_FAIL_WITH')
if failure:
    sys.stderr.write('fx could not start: ' + failure + '\n')
    sys.stderr.flush()
    sys.exit(1)
delay = os.environ.get('FX_PROBE_DELAY')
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

fn harness() -> AcpHarness {
    AcpHarness::fx().with_graces(Duration::from_millis(100), Duration::from_millis(100))
}

fn request(cwd: &Path, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        harness: None,
        model: Some("model-b".into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: cwd.display().to_string(),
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
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn controls() -> RunControls {
    let (_, rx) = mpsc::channel(8);
    RunControls {
        realtime: None,
        execution_lease: None,
        steering: rx,
        interrupt: CancellationToken::new(),
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(vec![]);
            rx
        }),
        turn: Default::default(),
    }
}

async fn collect(
    stream: Result<
        futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
        HarnessError,
    >,
) -> Vec<AgentEvent> {
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.unwrap().map(Result::unwrap).collect(),
    )
    .await
    .unwrap()
}

fn completed(events: &[AgentEvent]) -> bool {
    events.iter().any(|event| {
        matches!(
            event,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            }
        )
    })
}

fn configured(wrapper: &Path) -> AgentLaunch {
    AgentLaunch {
        binary: Some(wrapper.to_path_buf()),
        ..Default::default()
    }
}

fn with_env(wrapper: &Path, env: &[(&str, &str)]) -> AgentLaunch {
    AgentLaunch {
        env: env
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        ..configured(wrapper)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn configured_binary_is_used_and_clearing_returns_to_the_environment_override() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(HarnessId::Fx, configured(&wrapper));
    let harness = harness();
    assert_eq!(harness.launch_program().unwrap(), wrapper);
    assert_eq!(harness.executable_path(), Some(wrapper.clone()));
    assert!(harness.installed());
    let events = collect(harness.run(request(dir.path(), "hello"), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1);
    assert_eq!(invocations[0]["argv"], serde_json::json!(["acp"]));

    agent_launch::set(HarnessId::Fx, AgentLaunch::default());
    assert_eq!(harness.launch_program().unwrap(), fixture());
    assert_eq!(harness.executable_path(), Some(fixture()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_binary_that_cannot_run_fails_without_falling_back() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-fx");
    agent_launch::set(HarnessId::Fx, configured(&missing));
    let harness = harness();
    let expected = format!(
        "{} can't be run. Change it in Settings › Providers › fx.",
        missing.display()
    );
    match harness.launch_program().unwrap_err() {
        HarnessError::NotInstalled(message) => assert_eq!(message, expected),
        other => panic!("wrong error: {other:?}"),
    }
    assert!(!harness.installed());
    assert_eq!(harness.executable_path(), None);
    let error = match harness.run(request(dir.path(), "hello"), controls()).await {
        Ok(_) => panic!("the run started"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains(&expected), "{error}");
}

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_a_run_and_request_env_wins() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Fx,
        with_env(&wrapper, &[("FX_LAUNCH_TEST", "configured-value")]),
    );
    let harness = harness();
    let events = collect(harness.run(request(dir.path(), "first"), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let mut overridden = request(dir.path(), "second");
    overridden
        .env
        .insert("FX_LAUNCH_TEST".into(), "run-value".into());
    let events = collect(harness.run(overridden, controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert_eq!(invocations[0]["env_state"], "configured");
    assert_eq!(invocations[1]["env_state"], "run");
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_printed_by_a_failing_binary_is_redacted() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let secret = "fx-launch-secret-7d21c9";
    let mut launch = with_env(&wrapper, &[("FX_FAIL_WITH", secret)]);
    launch.secrets = BTreeSet::from(["FX_FAIL_WITH".to_owned()]);
    agent_launch::set(HarnessId::Fx, launch);
    let text = match harness()
        .run(request(dir.path(), "hello"), controls())
        .await
    {
        Err(error) => error.to_string(),
        Ok(stream) => format!("{:?}", collect(Ok(stream)).await),
    };
    assert!(text.contains("fx could not start: [redacted]"), "{text}");
    assert!(!text.contains(secret), "{text}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_warm_process_started_before_a_change_is_not_used() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(HarnessId::Fx, configured(&wrapper));
    let harness = harness();
    harness
        .prewarm("chat", request(dir.path(), "warm"))
        .await
        .unwrap();
    for _ in 0..150 {
        if !invocations(dir.path()).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    agent_launch::set(
        HarnessId::Fx,
        with_env(&wrapper, &[("FX_LAUNCH_TEST", "configured-value")]),
    );
    let events = collect(
        harness
            .run_warm("chat", request(dir.path(), "after the change"), controls())
            .await,
    )
    .await;
    assert!(completed(&events), "{events:?}");
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert_eq!(invocations[0]["env_state"], "missing");
    assert_eq!(invocations[1]["env_state"], "configured");
}

#[tokio::test(flavor = "current_thread")]
async fn overlapping_command_discovery_is_shared_only_until_the_launch_changes() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let harness = harness();
    agent_launch::set(
        HarnessId::Fx,
        with_env(
            &wrapper,
            &[
                ("FX_LAUNCH_TEST", "configured-value"),
                ("FX_PROBE_DELAY", "1"),
            ],
        ),
    );
    let overlapping = async {
        for _ in 0..150 {
            if !invocations(dir.path()).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(invocations(dir.path()).len(), 1);
        agent_launch::set(HarnessId::Fx, configured(&wrapper));
        harness.commands_for(dir.path()).await
    };
    let (first, second) = tokio::join!(harness.commands_for(dir.path()), overlapping);
    first.unwrap();
    second.unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert_eq!(invocations[0]["env_state"], "configured");
    assert_eq!(invocations[1]["env_state"], "missing");
}

#[tokio::test(flavor = "current_thread")]
async fn commands_in_a_folder_waiting_on_a_discovery_are_kept_for_the_launch_that_found_them() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let harness = harness();
    agent_launch::set(
        HarnessId::Fx,
        with_env(
            &wrapper,
            &[
                ("FX_LAUNCH_TEST", "configured-value"),
                ("FX_PROBE_DELAY", "1"),
            ],
        ),
    );
    let log = dir.path();
    let started = |n: usize| async move {
        for _ in 0..500 {
            if invocations(log).len() >= n {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let waiting = async {
        started(1).await;
        agent_launch::set(
            HarnessId::Fx,
            with_env(&wrapper, &[("FX_LAUNCH_TEST", "run-value")]),
        );
        let (waited, ()) = tokio::join!(harness.commands_for(dir.path()), async {
            agent_launch::set(
                HarnessId::Fx,
                with_env(&wrapper, &[("FX_PROBE_DELAY", "1")]),
            );
        });
        waited
    };
    let later = async {
        started(2).await;
        agent_launch::set(
            HarnessId::Fx,
            with_env(&wrapper, &[("FX_LAUNCH_TEST", "run-value")]),
        );
        harness.commands_for(dir.path()).await
    };
    let (first, second, third) =
        tokio::join!(harness.commands_for(dir.path()), waiting, later);
    first.unwrap();
    second.unwrap();
    third.unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 3, "{invocations:?}");
    assert_eq!(invocations[0]["env_state"], "configured");
    assert_eq!(invocations[1]["env_state"], "missing");
    assert_eq!(invocations[2]["env_state"], "run");
}

#[tokio::test(flavor = "current_thread")]
async fn commands_without_a_folder_are_found_again_after_the_launch_changes() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let harness = harness();
    agent_launch::set(HarnessId::Fx, configured(&wrapper));
    harness.commands().await.unwrap();
    harness.commands().await.unwrap();
    assert_eq!(invocations(dir.path()).len(), 1);
    agent_launch::set(
        HarnessId::Fx,
        with_env(&wrapper, &[("FX_LAUNCH_TEST", "configured-value")]),
    );
    harness.commands().await.unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert_eq!(invocations[0]["env_state"], "missing");
    assert_eq!(invocations[1]["env_state"], "configured");
}

#[tokio::test(flavor = "current_thread")]
async fn commands_without_a_folder_waiting_on_a_discovery_are_kept_for_the_launch_that_found_them() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let harness = harness();
    agent_launch::set(
        HarnessId::Fx,
        with_env(
            &wrapper,
            &[
                ("FX_LAUNCH_TEST", "configured-value"),
                ("FX_PROBE_DELAY", "1"),
            ],
        ),
    );
    let waiting = async {
        for _ in 0..150 {
            if !invocations(dir.path()).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        agent_launch::set(
            HarnessId::Fx,
            with_env(&wrapper, &[("FX_LAUNCH_TEST", "run-value")]),
        );
        let (waited, ()) = tokio::join!(harness.commands(), async {
            agent_launch::set(HarnessId::Fx, configured(&wrapper));
        });
        waited
    };
    let (first, second) = tokio::join!(harness.commands(), waiting);
    first.unwrap();
    second.unwrap();
    agent_launch::set(
        HarnessId::Fx,
        with_env(&wrapper, &[("FX_LAUNCH_TEST", "run-value")]),
    );
    harness.commands().await.unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 3);
    assert_eq!(invocations[0]["env_state"], "configured");
    assert_eq!(invocations[1]["env_state"], "missing");
    assert_eq!(invocations[2]["env_state"], "run");
}

#[tokio::test(flavor = "current_thread")]
async fn login_commands_get_the_configured_binary_and_env() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Fx,
        with_env(&wrapper, &[("FX_LAUNCH_TEST", "configured-value")]),
    );
    let harness = harness();
    let command = harness.cli_command(&["login"]).await.unwrap();
    let command = command.as_std();
    assert_eq!(command.get_program(), wrapper.as_os_str());
    assert_eq!(command.get_args().collect::<Vec<_>>(), ["login"]);
    let env: BTreeMap<_, _> = command.get_envs().collect();
    assert_eq!(
        env.get(std::ffi::OsStr::new("FX_LAUNCH_TEST")),
        Some(&Some(std::ffi::OsStr::new("configured-value")))
    );
    assert_eq!(
        env.get(std::ffi::OsStr::new("CLAUDE_CODE_ENTRYPOINT")),
        Some(&Some(std::ffi::OsStr::new("zeron")))
    );
    assert_eq!(
        env.get(std::ffi::OsStr::new("CLAUDECODE")),
        Some(&None),
        "cli_command login does not remove a parent's nested-agent marker"
    );

    unsafe {
        std::env::set_var("CLAUDECODE", "parent-agent");
    }
    let _ = tokio::time::timeout(
        Duration::from_secs(10),
        harness.sign_in_with(
            SignInOptions {
                method: Some("fx-test".into()),
                env: vec![("FX_LAUNCH_TEST".into(), "sign-in-value".into())],
                ..Default::default()
            },
            |_| {},
        ),
    )
    .await
    .unwrap();
    let _ = tokio::time::timeout(
        Duration::from_secs(10),
        harness.sign_in_with(
            SignInOptions {
                method: Some("fx-test".into()),
                ..Default::default()
            },
            |_| {},
        ),
    )
    .await
    .unwrap();
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 2);
    assert_eq!(invocations[0]["env_state"], "sign-in");
    assert_eq!(invocations[1]["env_state"], "configured");
    assert!(
        invocations
            .iter()
            .all(|call| call["claude_marker"].is_null()),
        "{invocations:?}"
    );
    assert!(
        invocations
            .iter()
            .all(|call| call["entrypoint"] == "zeron"),
        "{invocations:?}"
    );
}
