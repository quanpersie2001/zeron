#![cfg(unix)]

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::agent_launch::{self, AgentLaunch};
use zeron_harness::{CancellationToken, CodexHarness, Harness, RunControls, SteerMessage};
use zeron_proto::{
    AgentEvent, HarnessId, ReasoningLevel, RunRequest, SandboxLevel, UserInputAnswer,
};

static LAUNCH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct LaunchLock {
    _no_login_shell: EnvRestore,
    _guard: tokio::sync::MutexGuard<'static, ()>,
}

impl Drop for LaunchLock {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Codex, AgentLaunch::default());
    }
}

async fn lock() -> LaunchLock {
    let guard = LAUNCH_LOCK.lock().await;
    LaunchLock {
        _no_login_shell: EnvRestore::set("ZERON_NO_LOGIN_SHELL", "1"),
        _guard: guard,
    }
}

struct EnvRestore {
    key: &'static str,
    original: Option<OsString>,
}

impl EnvRestore {
    fn set(key: &'static str, value: impl AsRef<OsStr>) -> Self {
        let original = std::env::var_os(key);
        unsafe { std::env::set_var(key, value) };
        Self { key, original }
    }
}

impl Drop for EnvRestore {
    fn drop(&mut self) {
        match &self.original {
            Some(value) => unsafe { std::env::set_var(self.key, value) },
            None => unsafe { std::env::remove_var(self.key) },
        }
    }
}

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-codex.sh");
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    path
}

fn harness() -> CodexHarness {
    CodexHarness::new().with_graces(Duration::from_millis(20), Duration::from_millis(200))
}

fn write_executable(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace("'", "'\"'\"'"))
}

fn sh_quote_path(path: &Path) -> String {
    sh_quote(&path.display().to_string())
}

fn recording_codex(dir: &Path, name: &str, record: &Path, version: &str) -> PathBuf {
    recording_codex_with_env(dir, name, record, version, &[])
}

fn recording_codex_with_env(
    dir: &Path,
    name: &str,
    record: &Path,
    version: &str,
    env: &[(&str, &str)],
) -> PathBuf {
    let env_checks = env
        .iter()
        .map(|(key, expected)| {
            let marker = key
                .strip_prefix("ZERON_AGENT_")
                .unwrap_or(key)
                .to_ascii_lowercase();
            format!(
                "if [ \"${{{key}-}}\" = {} ]; then\n  printf 'env_{marker}=ok\\n'\nelse\n  printf 'env_{marker}=bad\\n'\nfi\n",
                sh_quote(expected),
            )
        })
        .collect::<String>();
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  printf '%s\n' 'codex-cli {version}'
  exit 0
fi
{{
  printf 'argc=%s\n' "$#"
  i=0
  for arg in "$@"; do
    printf 'arg%s=%s\n' "$i" "$arg"
    i=$((i + 1))
  done
{env_checks}}} >> {record}
exec {fixture} "$@"
"#,
        version = version,
        env_checks = env_checks,
        record = sh_quote_path(record),
        fixture = sh_quote_path(&fixture_path()),
    );
    write_executable(dir, name, &script)
}

fn launch(binary: &Path, args: &[&str], env: &[(&str, &str)]) -> AgentLaunch {
    AgentLaunch {
        binary: Some(binary.to_path_buf()),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        env: env
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        secrets: Default::default(),
        options: Default::default(),
        unreadable: Default::default(),
    }
}

fn recorded(record: &Path) -> String {
    std::fs::read_to_string(record).unwrap_or_default()
}

fn launch_count(record: &Path) -> usize {
    recorded(record).matches("argc=").count()
}

fn has_line(recorded: &str, line: &str) -> bool {
    recorded.lines().any(|found| found == line)
}

fn assert_launch_args(recorded: &str, expected: &[&str]) {
    assert!(
        recorded.contains(&format!("argc={}", expected.len())),
        "recorded argument count differs"
    );
    for (index, arg) in expected.iter().enumerate() {
        assert!(
            has_line(recorded, &format!("arg{index}={arg}")),
            "recorded arguments differ"
        );
    }
}

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        harness: None,
        model: Some("gpt-5.6-sol".into()),
        reasoning: Some(ReasoningLevel::Ultra),
        model_options: serde_json::Map::new(),
        cwd: String::new(),
        sandbox: SandboxLevel::WorkspaceWrite,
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

fn controls(
    answer_label: &'static str,
) -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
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
                    labels: vec![answer_label.into()],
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

async fn drain(
    mut stream: futures::stream::BoxStream<
        'static,
        Result<AgentEvent, zeron_harness::HarnessError>,
    >,
) -> Vec<AgentEvent> {
    tokio::time::timeout(Duration::from_secs(10), async move {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            events.push(event.expect("stream event"));
        }
        events
    })
    .await
    .expect("run finished in time")
}

async fn run_to_end(
    harness: &CodexHarness,
    req: RunRequest,
    controls: RunControls,
) -> Vec<AgentEvent> {
    let stream = harness.run(req, controls).await.expect("run starts");
    drain(stream).await
}

#[tokio::test]
async fn configured_binary_is_started_and_clearing_it_goes_back() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let configured_record = temp.path().join("configured.log");
    let fallback_record = temp.path().join("fallback.log");
    let configured = recording_codex(
        temp.path(),
        "configured-codex",
        &configured_record,
        "0.146.0",
    );
    let fallback = recording_codex(temp.path(), "fallback-codex", &fallback_record, "0.146.0");
    let _codex_executable = EnvRestore::set("CODEX_EXECUTABLE", &fallback);

    agent_launch::set(HarnessId::Codex, launch(&configured, &[], &[]));
    let harness = harness();
    let (first, _steer, _token) = controls("Yes");
    run_to_end(&harness, request("scenario:happy"), first).await;
    assert_eq!(launch_count(&configured_record), 1);
    assert_eq!(launch_count(&fallback_record), 0);

    agent_launch::set(HarnessId::Codex, AgentLaunch::default());
    let (second, _steer2, _token2) = controls("Yes");
    run_to_end(&harness, request("scenario:happy"), second).await;
    assert_eq!(launch_count(&fallback_record), 1);
}

#[tokio::test]
async fn a_configured_binary_that_cannot_run_says_where_to_change_it() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing-codex");
    agent_launch::set(HarnessId::Codex, launch(&missing, &[], &[]));
    let (run, _steer, _token) = controls("Yes");
    let error = match harness().run(request("scenario:happy"), run).await {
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
            "{} can't be run. Change it in Settings › Providers › Codex.",
            missing.display()
        )
    );
}

#[tokio::test]
async fn run_argv_is_app_server_then_the_configured_args_with_the_env() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("launch.log");
    let exe = recording_codex_with_env(
        temp.path(),
        "codex",
        &record,
        "0.146.0",
        &[("ZERON_AGENT_SETTING", "from-settings")],
    );
    agent_launch::set(
        HarnessId::Codex,
        launch(
            &exe,
            &["--profile", "zeron-test"],
            &[("ZERON_AGENT_SETTING", "from-settings")],
        ),
    );
    let (run, _steer, _token) = controls("Yes");
    run_to_end(&harness(), request("scenario:happy"), run).await;
    let recorded = recorded(&record);
    assert_launch_args(&recorded, &["app-server", "--profile", "zeron-test"]);
    assert!(
        has_line(&recorded, "env_setting=ok"),
        "configured environment was not applied"
    );
}

#[tokio::test]
async fn run_request_env_beats_the_settings_env() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("launch.log");
    let exe = recording_codex_with_env(
        temp.path(),
        "codex",
        &record,
        "0.146.0",
        &[("ZERON_AGENT_SHARED", "from-request")],
    );
    agent_launch::set(
        HarnessId::Codex,
        launch(&exe, &[], &[("ZERON_AGENT_SHARED", "from-settings")]),
    );
    let mut req = request("scenario:happy");
    req.env
        .insert("ZERON_AGENT_SHARED".into(), "from-request".into());
    let (run, _steer, _token) = controls("Yes");
    run_to_end(&harness(), req, run).await;
    assert!(
        has_line(&recorded(&record), "env_shared=ok"),
        "run environment did not override the configured environment"
    );
}

#[tokio::test]
async fn model_discovery_gets_the_args_and_env() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("launch.log");
    let exe = recording_codex_with_env(
        temp.path(),
        "codex",
        &record,
        "0.146.0",
        &[("ZERON_AGENT_SETTING", "discovery")],
    );
    agent_launch::set(
        HarnessId::Codex,
        launch(
            &exe,
            &["--profile", "catalog"],
            &[("ZERON_AGENT_SETTING", "discovery")],
        ),
    );
    let _codex_home = EnvRestore::set("CODEX_HOME", temp.path());
    let models = harness().models().await.expect("models");
    assert!(models.iter().any(|model| model.id == "gpt-5.6-sol"));
    let recorded = recorded(&record);
    assert_launch_args(&recorded, &["app-server", "--profile", "catalog"]);
    assert!(
        has_line(&recorded, "env_setting=ok"),
        "configured environment was not applied to model discovery"
    );
}

fn with_config_dir(mut launch: AgentLaunch, dir: &Path) -> AgentLaunch {
    launch.options.insert(
        agent_launch::CONFIG_DIR.key,
        dir.to_string_lossy().into_owned().into(),
    );
    launch
}

#[tokio::test]
async fn runs_and_discovery_get_the_configured_codex_home_and_the_run_env_still_wins() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let configured = temp.path().join("configured-home");
    std::fs::create_dir_all(&configured).unwrap();
    let configured_text = configured.to_string_lossy().into_owned();
    let _codex_home = EnvRestore::set("CODEX_HOME", temp.path().join("process-home"));
    let record = temp.path().join("launch.log");
    let exe = recording_codex_with_env(
        temp.path(),
        "codex",
        &record,
        "0.146.0",
        &[("CODEX_HOME", &configured_text)],
    );
    agent_launch::set(
        HarnessId::Codex,
        with_config_dir(launch(&exe, &[], &[]), &configured),
    );
    let (run, _steer, _token) = controls("Yes");
    run_to_end(&harness(), request("scenario:happy"), run).await;
    harness().models().await.expect("models");
    let _ = harness().skills(temp.path()).await;
    assert_eq!(launch_count(&record), 3);
    assert_eq!(recorded(&record).matches("env_codex_home=ok").count(), 3);

    let mut managed = request("scenario:happy");
    managed
        .env
        .insert("CODEX_HOME".into(), "/managed/codex-home".into());
    let (run, _steer, _token) = controls("Yes");
    run_to_end(&harness(), managed, run).await;
    assert_eq!(launch_count(&record), 4);
    assert_eq!(recorded(&record).matches("env_codex_home=bad").count(), 1);
}

fn env_is(cmd: &zeron_harness::process::Command, key: &str, expected: &OsStr) -> bool {
    cmd.as_std()
        .get_envs()
        .any(|(name, value)| name == OsStr::new(key) && value == Some(expected))
}

fn env_removed(cmd: &zeron_harness::process::Command, key: &str) -> bool {
    cmd.as_std()
        .get_envs()
        .any(|(name, value)| name == OsStr::new(key) && value.is_none())
}

#[tokio::test]
async fn login_command_has_the_env_not_the_args_and_the_passed_codex_home() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("launch.log");
    let exe = recording_codex(temp.path(), "codex", &record, "0.146.0");
    agent_launch::set(
        HarnessId::Codex,
        launch(
            &exe,
            &["--profile", "login"],
            &[("ZERON_AGENT_SETTING", "login-env")],
        ),
    );
    let home = temp.path().join("codex-home");
    let cmd = zeron_harness::codex::login_command(&home).expect("login command");
    assert_eq!(cmd.as_std().get_args().count(), 1);
    assert_eq!(cmd.as_std().get_args().next(), Some(OsStr::new("login")));
    assert!(
        env_is(&cmd, "ZERON_AGENT_SETTING", OsStr::new("login-env")),
        "configured environment was not applied to login"
    );
    assert!(
        env_is(&cmd, "CODEX_HOME", home.as_os_str()),
        "login did not use the passed CODEX_HOME"
    );
    assert!(
        env_is(&cmd, "CLAUDE_CODE_ENTRYPOINT", OsStr::new("zeron")),
        "login was not marked as a Zeron-owned child"
    );
    assert!(
        env_removed(&cmd, "CLAUDECODE"),
        "login does not remove a parent's nested-agent marker"
    );
}

#[tokio::test]
async fn startup_retry_keeps_the_launch_snapshot_from_the_first_attempt() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("old.log");
    let state = temp.path().join("attempts");
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  printf '%s\n' 'codex-cli 0.146.0'
  exit 0
fi
count=0
if [ -f {state} ]; then
  count=$(cat {state})
fi
count=$((count + 1))
printf '%s\n' "$count" > {state}
printf 'attempt=%s secret=%s\n' "$count" "${{ZERON_AGENT_SECRET-}}" >> {record}
if [ "$count" -eq 1 ]; then
  exit 1
fi
exec {fixture} "$@"
"#,
        state = sh_quote_path(&state),
        record = sh_quote_path(&record),
        fixture = sh_quote_path(&fixture_path()),
    );
    let old = write_executable(temp.path(), "old-codex", &script);
    let new_record = temp.path().join("new.log");
    let new = recording_codex(temp.path(), "new-codex", &new_record, "0.146.0");
    let old_secret = "old-launch-secret-12345";
    let new_secret = "new-launch-secret-12345";

    agent_launch::set(
        HarnessId::Codex,
        launch(&old, &[], &[("ZERON_AGENT_SECRET", old_secret)]),
    );
    let (run, _steer, _token) = controls("Yes");
    let stream = harness()
        .run(request("scenario:happy"), run)
        .await
        .expect("run starts");
    agent_launch::set(
        HarnessId::Codex,
        launch(&new, &[], &[("ZERON_AGENT_SECRET", new_secret)]),
    );
    drain(stream).await;

    let recorded = recorded(&record);
    assert!(
        has_line(&recorded, &format!("attempt=2 secret={old_secret}")),
        "retry did not keep the first launch snapshot: {recorded}"
    );
    assert!(
        !recorded.contains(new_secret),
        "the changed secret reached the old binary: {recorded}"
    );
    assert_eq!(launch_count(&new_record), 0);
}

#[tokio::test]
async fn warm_start_is_not_reused_after_args_change() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("launch.log");
    let exe = recording_codex(temp.path(), "codex", &record, "0.146.0");
    let harness = harness();

    agent_launch::set(HarnessId::Codex, launch(&exe, &["--one"], &[]));
    harness
        .prewarm("same", request("scenario:happy"))
        .await
        .expect("prewarm");
    assert_eq!(launch_count(&record), 1);
    let (first, _steer, _token) = controls("Yes");
    let stream = harness
        .run_warm("same", request("scenario:happy"), first)
        .await
        .expect("warm run starts");
    drain(stream).await;
    assert_eq!(
        launch_count(&record),
        1,
        "unchanged warm start was not reused"
    );

    agent_launch::set(HarnessId::Codex, launch(&exe, &["--two"], &[]));
    harness
        .prewarm("changed", request("scenario:happy"))
        .await
        .expect("prewarm");
    assert_eq!(launch_count(&record), 2);
    agent_launch::set(HarnessId::Codex, launch(&exe, &["--three"], &[]));
    let (second, _steer2, _token2) = controls("Yes");
    let stream = harness
        .run_warm("changed", request("scenario:happy"), second)
        .await
        .expect("warm run starts");
    drain(stream).await;
    assert_eq!(launch_count(&record), 3, "changed warm start was reused");
}

#[tokio::test]
async fn configured_binary_older_than_the_minimum_is_refused() {
    let _lock = lock().await;
    let temp = tempfile::tempdir().unwrap();
    let record = temp.path().join("launch.log");
    let exe = recording_codex(temp.path(), "codex", &record, "0.145.0");
    agent_launch::set(HarnessId::Codex, launch(&exe, &[], &[]));
    let (run, _steer, _token) = controls("Yes");
    let error = match harness().run(request("scenario:happy"), run).await {
        Err(error) => error,
        Ok(_) => panic!("old CLI was not refused"),
    };
    let message = error.to_string();
    assert!(
        message.contains("too old") && message.contains("0.146.0"),
        "old CLI was not refused"
    );
    assert_eq!(launch_count(&record), 0);
}
