#![cfg(unix)]

use futures::StreamExt;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::sync::{Mutex, MutexGuard, mpsc, oneshot};
use zeron_harness::{
    AcpHarness, CancellationToken, Harness, HarnessError, RunControls,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
    devin_executable: Option<OsString>,
    no_login_shell: Option<OsString>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Devin, AgentLaunch::default());
        unsafe {
            match &self.devin_executable {
                Some(value) => std::env::set_var("DEVIN_EXECUTABLE", value),
                None => std::env::remove_var("DEVIN_EXECUTABLE"),
            }
            match &self.no_login_shell {
                Some(value) => std::env::set_var("ZERON_NO_LOGIN_SHELL", value),
                None => std::env::remove_var("ZERON_NO_LOGIN_SHELL"),
            }
        }
    }
}

async fn launch_guard(discovered: &Path) -> LaunchGuard {
    let lock = LOCK.lock().await;
    let devin_executable = std::env::var_os("DEVIN_EXECUTABLE");
    let no_login_shell = std::env::var_os("ZERON_NO_LOGIN_SHELL");
    unsafe {
        std::env::set_var("DEVIN_EXECUTABLE", discovered);
        std::env::set_var("ZERON_NO_LOGIN_SHELL", "1");
    }
    agent_launch::set(HarnessId::Devin, AgentLaunch::default());
    LaunchGuard {
        _lock: lock,
        devin_executable,
        no_login_shell,
    }
}

fn acp_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp.sh")
}

fn write_wrapper(dir: &Path, name: &str) -> PathBuf {
    let wrapper = dir.join(name);
    let log = dir.join("invocations.jsonl");
    let log = serde_json::to_string(&log.to_string_lossy().as_ref()).unwrap();
    let fixture = serde_json::to_string(&acp_fixture().to_string_lossy().as_ref()).unwrap();
    let name = serde_json::to_string(name).unwrap();
    std::fs::write(
        &wrapper,
        format!(
            r#"#!/usr/bin/env python3
import json
import os
import sys

value = os.environ.get('DEVIN_LAUNCH_TEST')
state = {{'configured-value': 'configured', 'run-value': 'run'}}.get(value, 'missing')
with open({log}, 'a', encoding='utf-8') as output:
    output.write(json.dumps({{'binary': {name}, 'argv': sys.argv[1:], 'env_state': state}}) + '\n')
if sys.argv[1:] == ['models', 'list', '--format', 'json']:
    failure = os.environ.get('DEVIN_FAIL_WITH')
    if failure:
        sys.stderr.write('devin could not list models: ' + failure + '\n')
        sys.exit(1)
    print(json.dumps({{'families': [{{'variants': [{{'model_uid': {name} + '-' + state, 'label': state}}]}}]}}))
    sys.exit(0)
os.execv('/bin/sh', ['/bin/sh', {fixture}] + sys.argv[1:])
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

fn models_list(dir: &Path) -> Vec<serde_json::Value> {
    invocations(dir)
        .into_iter()
        .filter(|call| call["argv"] == serde_json::json!(["models", "list", "--format", "json"]))
        .collect()
}

fn harness() -> AcpHarness {
    AcpHarness::devin().with_graces(Duration::from_millis(100), Duration::from_millis(100))
}

fn request(cwd: &Path) -> RunRequest {
    RunRequest {
        prompt: "scenario:happy".into(),
        harness: None,
        model: None,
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
async fn models_list_uses_the_configured_binary_and_clearing_returns_to_discovery() {
    let dir = tempfile::tempdir().unwrap();
    let discovered = write_wrapper(dir.path(), "discovered");
    let _guard = launch_guard(&discovered).await;
    let wrapper = write_wrapper(dir.path(), "configured");
    agent_launch::set(HarnessId::Devin, configured(&wrapper));
    let harness = harness();
    assert_eq!(harness.launch_program().unwrap(), wrapper);
    assert_eq!(harness.executable_path(), Some(wrapper.clone()));
    assert_eq!(harness.models().await.unwrap()[0].id, "configured-missing");
    let events = collect(harness.run(request(dir.path()), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let binaries: Vec<_> = invocations(dir.path())
        .into_iter()
        .map(|call| call["binary"].clone())
        .collect();
    assert!(!binaries.is_empty());
    assert!(binaries.iter().all(|b| b == "configured"), "{binaries:?}");

    agent_launch::set(HarnessId::Devin, AgentLaunch::default());
    assert_eq!(harness.launch_program().unwrap(), discovered);
    assert_eq!(harness.models().await.unwrap()[0].id, "discovered-missing");
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_binary_that_cannot_run_fails_models_list_without_falling_back() {
    let dir = tempfile::tempdir().unwrap();
    let discovered = write_wrapper(dir.path(), "discovered");
    let _guard = launch_guard(&discovered).await;
    let missing = dir.path().join("missing-devin");
    agent_launch::set(HarnessId::Devin, configured(&missing));
    let harness = harness();
    let expected = format!(
        "{} can't be run. Change it in Settings › Providers › Devin.",
        missing.display()
    );
    match harness.models().await.unwrap_err() {
        HarnessError::NotInstalled(message) => assert_eq!(message, expected),
        other => panic!("wrong error: {other:?}"),
    }
    assert!(!harness.installed());
    let error = match harness.run(request(dir.path()), controls()).await {
        Ok(_) => panic!("the run started"),
        Err(error) => error.to_string(),
    };
    assert!(error.contains(&expected), "{error}");
    assert!(invocations(dir.path()).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_models_list_and_the_run_where_request_env_wins() {
    let dir = tempfile::tempdir().unwrap();
    let discovered = write_wrapper(dir.path(), "discovered");
    let _guard = launch_guard(&discovered).await;
    let wrapper = write_wrapper(dir.path(), "configured");
    agent_launch::set(
        HarnessId::Devin,
        with_env(&wrapper, &[("DEVIN_LAUNCH_TEST", "configured-value")]),
    );
    let harness = harness();
    assert_eq!(
        harness.models().await.unwrap()[0].id,
        "configured-configured"
    );
    let mut overridden = request(dir.path());
    overridden
        .env
        .insert("DEVIN_LAUNCH_TEST".into(), "run-value".into());
    let events = collect(harness.run(overridden, controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let calls = invocations(dir.path());
    let listed = models_list(dir.path());
    assert!(!listed.is_empty());
    assert!(
        listed.iter().all(|call| call["env_state"] == "configured"),
        "{calls:?}"
    );
    let acp: Vec<_> = calls
        .iter()
        .filter(|call| call["argv"] == serde_json::json!(["acp"]))
        .collect();
    assert_eq!(acp.len(), 1, "{calls:?}");
    assert_eq!(acp[0]["env_state"], "run");
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_printed_by_models_list_is_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let discovered = write_wrapper(dir.path(), "discovered");
    let _guard = launch_guard(&discovered).await;
    let wrapper = write_wrapper(dir.path(), "configured");
    let secret = "devin-launch-secret-4b8e1f";
    let mut launch = with_env(&wrapper, &[("DEVIN_FAIL_WITH", secret)]);
    launch.secrets = BTreeSet::from(["DEVIN_FAIL_WITH".to_owned()]);
    agent_launch::set(HarnessId::Devin, launch);
    let text = harness().models().await.unwrap_err().to_string();
    assert!(
        text.contains("devin could not list models: [redacted]"),
        "{text}"
    );
    assert!(!text.contains(secret), "{text}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_run_after_a_binary_change_maps_models_with_the_new_binary() {
    let dir = tempfile::tempdir().unwrap();
    let discovered = write_wrapper(dir.path(), "discovered");
    let _guard = launch_guard(&discovered).await;
    let first = write_wrapper(dir.path(), "first");
    let second = write_wrapper(dir.path(), "second");
    agent_launch::set(HarnessId::Devin, configured(&first));
    let harness = harness();
    assert_eq!(harness.models().await.unwrap()[0].id, "first-missing");
    agent_launch::set(HarnessId::Devin, configured(&second));
    let mut chosen = request(dir.path());
    chosen.model = Some("grok-4.5".into());
    let events = collect(harness.run(chosen, controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let listed: Vec<_> = models_list(dir.path())
        .into_iter()
        .map(|call| call["binary"].clone())
        .collect();
    assert_eq!(listed, ["first", "second"]);
}

#[tokio::test(flavor = "current_thread")]
async fn configured_args_reach_runs_and_warm_starts_but_not_discovery() {
    let dir = tempfile::tempdir().unwrap();
    let discovered = write_wrapper(dir.path(), "discovered");
    let _guard = launch_guard(&discovered).await;
    let wrapper = write_wrapper(dir.path(), "configured");
    agent_launch::set(
        HarnessId::Devin,
        AgentLaunch {
            args: vec!["--process-model".into(), "in-process".into()],
            ..configured(&wrapper)
        },
    );
    let harness = harness();
    let events = collect(harness.run(request(dir.path()), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    harness.prewarm("chat", request(dir.path())).await.unwrap();
    let with_args = serde_json::json!(["acp", "--process-model", "in-process"]);
    let started = || {
        invocations(dir.path())
            .iter()
            .filter(|call| call["argv"] == with_args)
            .count()
    };
    tokio::time::timeout(Duration::from_secs(10), async {
        while started() < 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    harness.discard_warm("chat").await;
    let _ = harness.models().await;
    let _ = harness.commands().await;
    let calls = invocations(dir.path());
    assert_eq!(
        calls
            .iter()
            .filter(|call| call["argv"] == with_args)
            .count(),
        2,
        "{calls:?}"
    );
    assert!(!models_list(dir.path()).is_empty(), "{calls:?}");
    assert!(
        calls
            .iter()
            .any(|call| call["argv"] == serde_json::json!(["acp"])),
        "{calls:?}"
    );
    assert!(
        calls.iter().all(|call| call["argv"] == with_args
            || call["argv"] == serde_json::json!(["acp"])
            || call["argv"] == serde_json::json!(["--version"])
            || call["argv"] == serde_json::json!(["models", "list", "--format", "json"])),
        "{calls:?}"
    );
}
