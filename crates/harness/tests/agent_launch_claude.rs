#![cfg(unix)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{
    CancellationToken, ClaudeHarness, Harness, RunControls, SteerMessage, agent_launch,
};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel, UserInputAnswer};

static LAUNCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Cleanup {
    vars: Vec<(&'static str, Option<OsString>)>,
}

impl Cleanup {
    fn new(names: &[&'static str]) -> Self {
        Self {
            vars: names
                .iter()
                .map(|name| (*name, std::env::var_os(name)))
                .collect(),
        }
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::ClaudeCode, Default::default());
        for (name, value) in &self.vars {
            unsafe {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }
}

fn isolate(dir: &Path) -> Cleanup {
    let cleanup = Cleanup::new(&[
        "CLAUDE_CODE_EXECUTABLE",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_SECURESTORAGE_CONFIG_DIR",
        "HOME",
        "ZERON_DEVICE_PLATFORM",
    ]);
    let home = dir.join("home");
    let config = dir.join("claude-config");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("CLAUDE_CONFIG_DIR", &config);
        std::env::remove_var("CLAUDE_SECURESTORAGE_CONFIG_DIR");
        std::env::set_var("ZERON_DEVICE_PLATFORM", "cloud");
        std::env::remove_var("CLAUDE_CODE_EXECUTABLE");
    }
    cleanup
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

fn fake_claude(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let root = dir.join(name);
    let record = root.join("records");
    std::fs::create_dir_all(&record).unwrap();
    let script = root.join("claude");
    let contents = r#"#!/bin/sh
record=__RECORD__
mode=run
for arg in "$@"; do
  [ "$arg" = "--version" ] && mode=version
  [ "$arg" = '{"disableAllHooks":true}' ] && mode=probe
  case "$arg" in "You generate session titles."*) mode=title ;; esac
done
capture="$record/invocation.$$"
{
  echo "mode=$mode"
  echo "argc=$#"
  i=0
  alpha=0
  beta=0
  for arg in "$@"; do
    i=$((i + 1))
    [ "$arg" = "--configured-alpha" ] && alpha=$i
    [ "$arg" = "configured-beta" ] && beta=$i
  done
  echo "alpha=$alpha"
  echo "beta=$beta"
  printf 'setting_env=%s\n' "${ZERON_TEST_SETTING_ENV-}"
  printf 'shared_env=%s\n' "${ZERON_TEST_SHARED_ENV-}"
  printf 'config_dir=%s\n' "${CLAUDE_CONFIG_DIR-}"
} > "$capture"
if [ "$mode" = "version" ]; then
  echo "claude 2.1.400"
  exit 0
fi
if [ "$mode" = "probe" ] && [ -n "${ZERON_TEST_PROBE_DELAY-}" ]; then
  sleep "$ZERON_TEST_PROBE_DELAY"
fi
read -r first || exit 1
case "$first" in
*'"request_id":"zeron_initialize"'*)
  printf '%s\n' '{"type":"control_response","response":{"subtype":"success","request_id":"zeron_initialize","response":{}}}'
  read -r first || exit 1
  ;;
*'"request_id":"zeron-command-probe"'*)
  printf '%s\n' '{"type":"control_response","response":{"subtype":"success","request_id":"zeron-command-probe","response":{"models":[{"value":"launch-test-model","displayName":"Launch Test Model"}],"commands":[{"name":"probe","description":"Probe","argumentHint":"input"}]}}}'
  exit 0
  ;;
esac
printf '%s\n' '{"type":"system","subtype":"init","model":"launch-test-model","tools":[],"cwd":"/tmp","session_id":"sess-launch"}'
if [ -n "${AGENT_LAUNCH_TEST_SECRET-}" ]; then
  printf 'fatal: %s\n' "$AGENT_LAUNCH_TEST_SECRET" >&2
  exit 1
fi
printf '%s\n' "{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"ok-alpha-$alpha-beta-$beta\",\"errors\":[],\"usage\":{\"input_tokens\":1,\"output_tokens\":1},\"session_id\":\"sess-launch\"}"
"#
    .replace("__RECORD__", &shell_quote(&record));
    std::fs::write(&script, contents).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, record)
}

#[derive(Default)]
struct Invocation {
    mode: String,
    argc: usize,
    alpha: usize,
    beta: usize,
    setting_env: String,
    shared_env: String,
    config_dir: String,
}

fn invocations(record: &Path) -> Vec<Invocation> {
    let mut paths: Vec<_> = std::fs::read_dir(record)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("invocation."))
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let mut invocation = Invocation::default();
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key {
                    "mode" => invocation.mode = value.into(),
                    "argc" => invocation.argc = value.parse().unwrap(),
                    "alpha" => invocation.alpha = value.parse().unwrap(),
                    "beta" => invocation.beta = value.parse().unwrap(),
                    "setting_env" => invocation.setting_env = value.into(),
                    "shared_env" => invocation.shared_env = value.into(),
                    "config_dir" => invocation.config_dir = value.into(),
                    _ => {}
                }
            }
            invocation
        })
        .collect()
}

fn runs(record: &Path) -> Vec<Invocation> {
    invocations(record)
        .into_iter()
        .filter(|invocation| invocation.mode == "run")
        .collect()
}

fn probes(record: &Path) -> Vec<Invocation> {
    invocations(record)
        .into_iter()
        .filter(|invocation| invocation.mode == "probe")
        .collect()
}

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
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
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
    let token = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(move |questions| {
            let (tx, rx) = oneshot::channel();
            let answers: Vec<UserInputAnswer> = questions
                .iter()
                .map(|q| UserInputAnswer {
                    question_id: q.id.clone(),
                    labels: vec!["A".into()],
                })
                .collect();
            let _ = tx.send(answers);
            rx
        }),
        steering: steer_rx,
        interrupt: token.clone(),
        turn: Default::default(),
    };
    (controls, steer_tx, token)
}

async fn run_to_end(harness: &ClaudeHarness, req: RunRequest) -> Vec<AgentEvent> {
    let (controls, _steer, _token) = controls();
    let stream = harness.run(req, controls).await.expect("run starts");
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("run finished in time")
}

async fn run_warm_to_end(harness: &ClaudeHarness, key: &str, req: RunRequest) -> Vec<AgentEvent> {
    let (controls, _steer, _token) = controls();
    let stream = harness
        .run_warm(key, req, controls)
        .await
        .expect("warm run starts");
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("warm run finished in time")
}

fn done_result(events: &[AgentEvent]) -> &str {
    events
        .iter()
        .find_map(|event| match event {
            AgentEvent::Done {
                result: Some(result),
                ..
            } => Some(result.as_str()),
            _ => None,
        })
        .expect("done result")
}

fn assert_completed(events: &[AgentEvent]) {
    assert!(
        events.iter().any(|event| matches!(
            event,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            }
        )),
        "{events:?}"
    );
}

fn launch(binary: PathBuf) -> agent_launch::AgentLaunch {
    agent_launch::AgentLaunch {
        binary: Some(binary),
        ..Default::default()
    }
}

#[tokio::test]
async fn the_configured_binary_starts_and_clearing_it_goes_back() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (configured, configured_records) = fake_claude(dir.path(), "configured");
    let (fallback, fallback_records) = fake_claude(dir.path(), "fallback");
    unsafe { std::env::set_var("CLAUDE_CODE_EXECUTABLE", &fallback) };

    agent_launch::set(HarnessId::ClaudeCode, launch(configured));
    let harness = ClaudeHarness::new();
    assert_completed(&run_to_end(&harness, request("first")).await);
    assert_eq!(runs(&configured_records).len(), 1);
    assert!(runs(&fallback_records).is_empty());

    agent_launch::set(HarnessId::ClaudeCode, Default::default());
    assert_completed(&run_to_end(&harness, request("second")).await);
    assert_eq!(runs(&fallback_records).len(), 1);
}

#[tokio::test]
async fn a_configured_binary_that_cannot_run_says_where_to_change_it() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let missing = dir.path().join("missing-claude");
    agent_launch::set(HarnessId::ClaudeCode, launch(missing.clone()));
    let (run, _steer, _token) = controls();
    let error = match ClaudeHarness::new().run(request("hi"), run).await {
        Err(error) => error,
        Ok(_) => panic!("a missing configured binary started"),
    };
    let message = match error {
        zeron_harness::HarnessError::NotInstalled(message) => message,
        other => panic!("wrong error: {other:?}"),
    };
    assert_eq!(
        message,
        format!(
            "{} can't be run. Change it in Settings › Providers › Claude Code.",
            missing.display()
        )
    );
}

#[tokio::test]
async fn with_executable_still_wins_over_the_configured_binary() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (configured, configured_records) = fake_claude(dir.path(), "configured");
    let (explicit, explicit_records) = fake_claude(dir.path(), "explicit");
    agent_launch::set(HarnessId::ClaudeCode, launch(configured));

    let harness = ClaudeHarness::new().with_executable(explicit);
    assert_completed(&run_to_end(&harness, request("hi")).await);
    assert!(runs(&configured_records).is_empty());
    assert_eq!(runs(&explicit_records).len(), 1);
}

#[tokio::test]
async fn a_chat_run_gets_the_configured_args_last_and_the_configured_env() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path(), "configured");
    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary),
            args: vec!["--configured-alpha".into(), "configured-beta".into()],
            env: BTreeMap::from([("ZERON_TEST_SETTING_ENV".into(), "from-settings".into())]),
            secrets: Default::default(),
            options: Default::default(),
            unreadable: Default::default(),
        },
    );

    assert_completed(&run_to_end(&ClaudeHarness::new(), request("hi")).await);
    let invocations = runs(&records);
    assert_eq!(invocations.len(), 1);
    let invocation = &invocations[0];
    assert_eq!(invocation.alpha, invocation.argc - 1);
    assert_eq!(invocation.beta, invocation.argc);
    assert!(invocation.setting_env == "from-settings");
}

#[tokio::test]
async fn warm_start_is_not_reused_after_the_configured_args_change() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, _records) = fake_claude(dir.path(), "configured");
    let mut configured = agent_launch::AgentLaunch {
        binary: Some(binary),
        args: vec!["--configured-alpha".into()],
        ..Default::default()
    };
    agent_launch::set(HarnessId::ClaudeCode, configured.clone());
    let harness = ClaudeHarness::new().with_graces(
        Duration::from_millis(20),
        Duration::from_millis(100),
    );

    harness
        .prewarm("same", request("hi"))
        .await
        .expect("prewarm");
    let events = run_warm_to_end(&harness, "same", request("hi")).await;
    assert_completed(&events);
    assert!(
        done_result(&events).contains("-beta-0"),
        "{}",
        done_result(&events)
    );

    harness
        .prewarm("changed", request("hi"))
        .await
        .expect("prewarm");
    configured.args = vec!["--configured-alpha".into(), "configured-beta".into()];
    agent_launch::set(HarnessId::ClaudeCode, configured);
    let events = run_warm_to_end(&harness, "changed", request("hi")).await;
    assert_completed(&events);
    assert!(
        !done_result(&events).contains("-beta-0"),
        "{}",
        done_result(&events)
    );
}

#[tokio::test]
async fn run_request_env_wins_over_the_configured_env() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path(), "configured");
    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary),
            env: BTreeMap::from([("ZERON_TEST_SHARED_ENV".into(), "from-settings".into())]),
            ..Default::default()
        },
    );
    let mut request = request("hi");
    request
        .env
        .insert("ZERON_TEST_SHARED_ENV".into(), "from-request".into());

    assert_completed(&run_to_end(&ClaudeHarness::new(), request).await);
    let invocations = runs(&records);
    assert_eq!(invocations.len(), 1);
    assert!(invocations[0].shared_env == "from-request");
}

#[tokio::test]
async fn discovery_gets_the_configured_env_but_not_the_configured_args() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path(), "configured");
    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary),
            args: vec!["--configured-alpha".into(), "configured-beta".into()],
            env: BTreeMap::from([("ZERON_TEST_SETTING_ENV".into(), "from-settings".into())]),
            secrets: Default::default(),
            options: Default::default(),
            unreadable: Default::default(),
        },
    );

    let commands = ClaudeHarness::new().commands().await.unwrap();
    assert!(commands.iter().any(|command| command.name == "probe"));
    let probes: Vec<_> = invocations(&records)
        .into_iter()
        .filter(|invocation| invocation.mode == "probe")
        .collect();
    assert_eq!(probes.len(), 1);
    assert!(probes[0].setting_env == "from-settings");
    assert_eq!(probes[0].alpha, 0);
    assert_eq!(probes[0].beta, 0);
}

fn with_config_dir(binary: PathBuf, dir: &Path) -> agent_launch::AgentLaunch {
    agent_launch::AgentLaunch {
        binary: Some(binary),
        options: BTreeMap::from([(
            agent_launch::CONFIG_DIR.key,
            dir.to_string_lossy().into_owned().into(),
        )]),
        ..Default::default()
    }
}

#[tokio::test]
async fn runs_and_discovery_get_the_configured_config_dir_and_accounts_still_win() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path(), "configured");
    let custom = dir.path().join("custom-config");
    std::fs::create_dir_all(&custom).unwrap();
    agent_launch::set(HarnessId::ClaudeCode, with_config_dir(binary, &custom));
    let custom = custom.to_string_lossy().into_owned();

    assert_completed(&run_to_end(&ClaudeHarness::new(), request("hi")).await);
    ClaudeHarness::new().commands().await.unwrap();
    let mut pinned = request("pinned");
    pinned
        .env
        .insert("CLAUDE_CONFIG_DIR".into(), "/accounts/pinned".into());
    assert_completed(&run_to_end(&ClaudeHarness::new(), pinned).await);

    let runs = runs(&records);
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].config_dir, custom);
    assert_eq!(runs[1].config_dir, "/accounts/pinned");
    let probes = probes(&records);
    assert!(!probes.is_empty());
    assert!(probes.iter().all(|probe| probe.config_dir == custom));
}

#[tokio::test]
async fn claude_readers_use_the_configured_config_dir_before_the_process_env() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, _records) = fake_claude(dir.path(), "configured");
    let custom = dir.path().join("custom-config");
    std::fs::create_dir_all(custom.join("commands")).unwrap();
    std::fs::write(
        custom.join("commands").join("probe.md"),
        "---\ndescription: From the configured dir\n---\nbody\n",
    )
    .unwrap();
    std::fs::write(
        custom.join(".claude.json"),
        r#"{"mcpServers":{"custom":{"command":"custom-mcp","args":["--from-config-dir"]}}}"#,
    )
    .unwrap();
    std::fs::write(
        custom.join("settings.json"),
        r#"{"model":"config-dir-model"}"#,
    )
    .unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let env_dir = PathBuf::from(std::env::var_os("CLAUDE_CONFIG_DIR").unwrap());

    assert_eq!(zeron_harness::claude::refresh_lock::config_dir(), env_dir);
    agent_launch::set(HarnessId::ClaudeCode, with_config_dir(binary, &custom));
    assert_eq!(
        agent_launch::config_dir(HarnessId::ClaudeCode),
        Some(custom.clone())
    );
    assert_eq!(zeron_harness::claude::refresh_lock::config_dir(), custom);
    let servers = zeron_harness::claude::configured_mcp_servers(&BTreeMap::new(), &project);
    assert!(
        servers
            .iter()
            .any(|(command, args)| command == "custom-mcp" && args == &["--from-config-dir"]),
        "{servers:?}"
    );
    assert!(
        ClaudeHarness::new()
            .fallback_models()
            .iter()
            .any(|model| model.id == "config-dir-model")
    );
    let skills = ClaudeHarness::new()
        .skills(&project)
        .await
        .unwrap()
        .unwrap_or_default();
    assert!(
        skills
            .iter()
            .any(|skill| skill.name == "probe" && skill.path.starts_with(custom.to_str().unwrap())),
        "{skills:?}"
    );
}

#[tokio::test]
async fn titles_do_not_get_the_configured_args() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path(), "configured");
    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary),
            args: vec!["--configured-alpha".into(), "configured-beta".into()],
            ..Default::default()
        },
    );

    let (controls, _steer, _token) = controls();
    let stream = ClaudeHarness::new()
        .run_title(request("fix the login bug"), controls)
        .await
        .unwrap();
    let events = tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("title finished in time");
    assert_completed(&events);
    let titles: Vec<_> = invocations(&records)
        .into_iter()
        .filter(|invocation| invocation.mode == "title")
        .collect();
    assert_eq!(titles.len(), 1);
    assert_eq!(titles[0].alpha, 0);
    assert_eq!(titles[0].beta, 0);
}

#[tokio::test]
async fn stderr_in_a_turn_error_hides_the_configured_env_value() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, _records) = fake_claude(dir.path(), "configured");
    let secret = "stderr-launch-secret-12345";
    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary),
            env: BTreeMap::from([(
                "AGENT_LAUNCH_TEST_SECRET".into(),
                secret.into(),
            )]),
            secrets: std::collections::BTreeSet::from(["AGENT_LAUNCH_TEST_SECRET".into()]),
            ..Default::default()
        },
    );

    let events = run_to_end(&ClaudeHarness::new(), request("hi")).await;
    let error = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::Done {
                status: DoneStatus::Errored,
                error: Some(error),
                ..
            } => Some(error.as_str()),
            _ => None,
        })
        .expect("errored done");
    assert!(error.contains("[redacted]"), "{error}");
    assert!(!error.contains(secret), "{error}");
}

#[tokio::test]
async fn overlapping_command_discovery_is_shared_only_until_the_launch_changes() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path(), "configured");
    agent_launch::set(HarnessId::ClaudeCode, launch(binary.clone()));
    let harness = ClaudeHarness::new();

    let (first, second) = tokio::join!(
        harness.commands_for(dir.path()),
        harness.commands_for(dir.path())
    );
    first.unwrap();
    second.unwrap();
    assert_eq!(probes(&records).len(), 1);

    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary.clone()),
            env: BTreeMap::from([
                ("ZERON_TEST_PROBE_DELAY".into(), "3".into()),
                ("ZERON_TEST_SETTING_ENV".into(), "from-settings".into()),
            ]),
            ..Default::default()
        },
    );
    let overlapping = async {
        for _ in 0..150 {
            if probes(&records).len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(probes(&records).len(), 2);
        agent_launch::set(HarnessId::ClaudeCode, launch(binary.clone()));
        harness.commands_for(dir.path()).await
    };
    let (first, second) = tokio::join!(harness.commands_for(dir.path()), overlapping);
    first.unwrap();
    second.unwrap();
    let probes = probes(&records);
    assert_eq!(probes.len(), 3);
    assert_eq!(
        probes
            .iter()
            .filter(|probe| probe.setting_env == "from-settings")
            .count(),
        1
    );
}
