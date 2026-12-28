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
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, RunRequest, UserInputAnswer};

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

fn fake_claude(root: &Path) -> (PathBuf, PathBuf) {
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
  printf 'arg=%s\n' "$@"
  printf 'setting_env=%s\n' "${ZERON_TEST_SETTING_ENV-}"
  printf 'config_dir=%s\n' "${CLAUDE_CONFIG_DIR-}"
} > "$capture"
if [ "$mode" = "version" ]; then
  echo "claude 2.1.400"
  exit 0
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
printf '%s\n' '{"type":"result","subtype":"success","result":"ok","errors":[],"usage":{"input_tokens":1,"output_tokens":1},"session_id":"sess-launch"}'
"#
    .replace("__RECORD__", &shell_quote(&record));
    std::fs::write(&script, contents).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, record)
}

fn invocations(record: &Path, mode: &str) -> Vec<String> {
    let mut paths: Vec<_> = std::fs::read_dir(record)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    let marker = format!("mode={mode}");
    paths
        .into_iter()
        .map(|path| std::fs::read_to_string(path).unwrap())
        .filter(|text| text.lines().next() == Some(marker.as_str()))
        .collect()
}

fn request(prompt: &str) -> RunRequest {
    serde_json::from_value(serde_json::json!({
        "prompt": prompt, "cwd": "", "sandbox": "danger-full-access", "autoApprove": true
    }))
    .unwrap()
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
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
        interrupt: CancellationToken::new(),
        turn: Default::default(),
    };
    (controls, steer_tx)
}

async fn run_to_end(req: RunRequest, title: bool) {
    let harness = ClaudeHarness::new();
    let (controls, _steer) = controls();
    let stream = if title {
        harness.run_title(req, controls).await
    } else {
        harness.run(req, controls).await
    }
    .expect("run starts");
    let events = tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("run finished in time");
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

#[tokio::test]
async fn chat_and_discovery_get_the_env_but_only_chat_gets_the_args() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, records) = fake_claude(dir.path());
    agent_launch::set(
        HarnessId::ClaudeCode,
        agent_launch::AgentLaunch {
            binary: Some(binary),
            args: vec!["--configured-alpha".into(), "configured-beta".into()],
            env: BTreeMap::from([("ZERON_TEST_SETTING_ENV".into(), "from-settings".into())]),
            secrets: Default::default(),
            options: Default::default(),
        },
    );

    run_to_end(request("hi"), false).await;
    run_to_end(request("fix the login bug"), true).await;
    let commands = ClaudeHarness::new().commands().await.unwrap();
    assert!(commands.iter().any(|command| command.name == "probe"));

    for mode in ["run", "probe", "title"] {
        let logs = invocations(&records, mode);
        assert_eq!(logs.len(), 1, "{mode}: {logs:?}");
        let args: Vec<_> = logs[0]
            .lines()
            .filter_map(|line| line.strip_prefix("arg="))
            .collect();
        if mode != "title" {
            assert!(
                logs[0]
                    .lines()
                    .any(|line| line == "setting_env=from-settings")
            );
        }
        let configured = ["--configured-alpha", "configured-beta"];
        if mode == "run" {
            assert!(args.ends_with(&configured), "{args:?}");
        } else {
            assert!(
                !args.iter().any(|arg| configured.contains(arg)),
                "{mode}: {args:?}"
            );
        }
    }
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
    let (binary, records) = fake_claude(dir.path());
    let custom = dir.path().join("custom-config");
    std::fs::create_dir_all(&custom).unwrap();
    agent_launch::set(HarnessId::ClaudeCode, with_config_dir(binary, &custom));
    let custom = custom.to_string_lossy().into_owned();

    run_to_end(request("hi"), false).await;
    ClaudeHarness::new().commands().await.unwrap();
    let mut pinned = request("pinned");
    pinned
        .env
        .insert("CLAUDE_CONFIG_DIR".into(), "/accounts/pinned".into());
    run_to_end(pinned, false).await;

    let runs = invocations(&records, "run");
    let configured = format!("config_dir={custom}");
    assert_eq!(runs.len(), 2);
    assert!(runs[0].lines().any(|line| line == configured));
    assert!(
        runs[1]
            .lines()
            .any(|line| line == "config_dir=/accounts/pinned")
    );
    let probes = invocations(&records, "probe");
    assert!(!probes.is_empty());
    assert!(
        probes
            .iter()
            .all(|text| text.lines().any(|line| line == configured))
    );
}

#[tokio::test]
async fn claude_readers_use_the_configured_config_dir_before_the_process_env() {
    let _lock = LAUNCH_LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let _cleanup = isolate(dir.path());
    let (binary, _records) = fake_claude(dir.path());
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
