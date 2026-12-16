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
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

const SAVED: &[&str] = &[
    "GROK_EXECUTABLE",
    "ZERON_NO_LOGIN_SHELL",
    "ZERON_ADAPTERS_DIR",
    "PATH",
    "HOME",
];

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
    _root: tempfile::TempDir,
    saved: Vec<(&'static str, Option<OsString>)>,
    npm_log: PathBuf,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Grok, AgentLaunch::default());
        unsafe {
            for (key, value) in &self.saved {
                match value {
                    Some(value) => std::env::set_var(key, value),
                    None => std::env::remove_var(key),
                }
            }
        }
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    let saved = SAVED
        .iter()
        .map(|key| (*key, std::env::var_os(key)))
        .collect();
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let home = root.path().join("home");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let npm_log = root.path().join("npm.log");
    let npm = bin.join("npm");
    std::fs::write(
        &npm,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n",
            npm_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut path = OsString::from(&bin);
    path.push(":/usr/bin:/bin");
    unsafe {
        std::env::remove_var("GROK_EXECUTABLE");
        std::env::set_var("ZERON_NO_LOGIN_SHELL", "1");
        std::env::set_var("ZERON_ADAPTERS_DIR", root.path().join("adapters"));
        std::env::set_var("PATH", path);
        std::env::set_var("HOME", &home);
    }
    agent_launch::set(HarnessId::Grok, AgentLaunch::default());
    LaunchGuard {
        _lock: lock,
        _root: root,
        saved,
        npm_log,
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp.sh")
}

fn write_wrapper(dir: &Path) -> PathBuf {
    let wrapper = dir.join("grok-wrapper.py");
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

value = os.environ.get('GROK_LAUNCH_TEST')
state = {{'configured-value': 'configured', 'run-value': 'run'}}.get(value, 'missing')
with open({log}, 'a', encoding='utf-8') as output:
    output.write(json.dumps({{'argv': sys.argv[1:], 'env_state': state}}) + '\n')
failure = os.environ.get('GROK_FAIL_WITH')
if failure:
    sys.stderr.write('grok could not start: ' + failure + '\n')
    sys.stderr.flush()
    sys.exit(1)
os.execv('/bin/sh', ['/bin/sh', {fixture}] + sys.argv[1:])
"#
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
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
    AcpHarness::grok().with_graces(Duration::from_millis(100), Duration::from_millis(100))
}

fn request(cwd: &Path, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: format!("scenario:permission-meta {prompt}"),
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
async fn configured_binary_is_used_instead_of_the_managed_install() {
    let guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    let harness = harness();
    assert_eq!(
        harness.launch_program().unwrap(),
        guard.npm_log.with_file_name("bin").join("npm")
    );

    agent_launch::set(HarnessId::Grok, configured(&wrapper));
    assert_eq!(harness.launch_program().unwrap(), wrapper);
    assert_eq!(harness.executable_path(), Some(wrapper.clone()));
    assert!(harness.installed());
    let events = collect(harness.run(request(dir.path(), "hello"), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1);
    assert_eq!(
        invocations[0]["argv"],
        serde_json::json!(["--no-auto-update", "agent", "--no-leader", "stdio"])
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!guard.npm_log.exists(), "npm ran");

    agent_launch::set(HarnessId::Grok, AgentLaunch::default());
    unsafe { std::env::set_var("GROK_EXECUTABLE", fixture()) };
    assert_eq!(harness.launch_program().unwrap(), fixture());
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_binary_that_cannot_run_fails_without_falling_back() {
    let guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-grok");
    agent_launch::set(HarnessId::Grok, configured(&missing));
    let harness = harness();
    let expected = format!(
        "{} can't be run. Change it in Settings › Providers › Grok.",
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
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!guard.npm_log.exists(), "npm ran");
}

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_a_run_and_request_env_wins() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Grok,
        with_env(&wrapper, &[("GROK_LAUNCH_TEST", "configured-value")]),
    );
    let harness = harness();
    let events = collect(harness.run(request(dir.path(), "first"), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    let mut overridden = request(dir.path(), "second");
    overridden
        .env
        .insert("GROK_LAUNCH_TEST".into(), "run-value".into());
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
    let secret = "grok-launch-secret-5e8a13";
    let mut launch = with_env(&wrapper, &[("GROK_FAIL_WITH", secret)]);
    launch.secrets = BTreeSet::from(["GROK_FAIL_WITH".to_owned()]);
    agent_launch::set(HarnessId::Grok, launch);
    let text = match harness()
        .run(request(dir.path(), "hello"), controls())
        .await
    {
        Err(error) => error.to_string(),
        Ok(stream) => format!("{:?}", collect(Ok(stream)).await),
    };
    assert!(text.contains("grok could not start: [redacted]"), "{text}");
    assert!(!text.contains(secret), "{text}");
}

#[tokio::test(flavor = "current_thread")]
async fn the_login_command_gets_the_configured_binary_and_env() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Grok,
        with_env(&wrapper, &[("GROK_LAUNCH_TEST", "configured-value")]),
    );
    let command = harness()
        .cli_command(&["--no-auto-update", "login", "--device-auth"])
        .await
        .unwrap();
    let command = command.as_std();
    assert_eq!(command.get_program(), wrapper.as_os_str());
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        ["--no-auto-update", "login", "--device-auth"]
    );
    let env: BTreeMap<_, _> = command.get_envs().collect();
    assert_eq!(
        env.get(std::ffi::OsStr::new("GROK_LAUNCH_TEST")),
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
}

#[tokio::test(flavor = "current_thread")]
async fn configured_args_follow_zeron_s_own_at_runs_warm_starts_and_discovery_but_not_login() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let wrapper = write_wrapper(dir.path());
    agent_launch::set(
        HarnessId::Grok,
        AgentLaunch {
            args: vec!["--log-level".into(), "debug".into()],
            ..configured(&wrapper)
        },
    );
    let harness = harness();
    let events = collect(harness.run(request(dir.path(), "hello"), controls()).await).await;
    assert!(completed(&events), "{events:?}");
    harness
        .prewarm("chat", request(dir.path(), "warm"))
        .await
        .unwrap();
    let _ = harness.models().await;
    let _ = harness.commands().await;
    let expected = serde_json::json!([
        "--no-auto-update",
        "agent",
        "--no-leader",
        "stdio",
        "--log-level",
        "debug"
    ]);
    let spawned = || -> Vec<_> {
        invocations(dir.path())
            .into_iter()
            .filter(|call| call["argv"] != serde_json::json!(["--version"]))
            .collect()
    };
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while spawned().len() < 4 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let invocations = spawned();
    assert_eq!(invocations.len(), 4, "{invocations:?}");
    assert!(
        invocations.iter().all(|call| call["argv"] == expected),
        "{invocations:?}"
    );
    harness.discard_warm("chat").await;

    let command = harness
        .cli_command(&["--no-auto-update", "login", "--device-auth"])
        .await
        .unwrap();
    assert_eq!(
        command.as_std().get_args().collect::<Vec<_>>(),
        ["--no-auto-update", "login", "--device-auth"]
    );
}
