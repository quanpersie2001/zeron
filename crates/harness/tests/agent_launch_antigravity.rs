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
    AcpHarness, CancellationToken, Harness, RunControls,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::{HarnessId, RunRequest, SandboxLevel};

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
    no_login_shell: Option<OsString>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Antigravity, AgentLaunch::default());
        unsafe {
            match &self.no_login_shell {
                Some(value) => std::env::set_var("ZERON_NO_LOGIN_SHELL", value),
                None => std::env::remove_var("ZERON_NO_LOGIN_SHELL"),
            }
        }
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    let no_login_shell = std::env::var_os("ZERON_NO_LOGIN_SHELL");
    unsafe {
        std::env::set_var("ZERON_NO_LOGIN_SHELL", "1");
    }
    agent_launch::set(HarnessId::Antigravity, AgentLaunch::default());
    LaunchGuard {
        _lock: lock,
        no_login_shell,
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh")
}

fn write_wrapper(dir: &Path) -> PathBuf {
    let wrapper = dir.join("agy-wrapper.sh");
    let log = dir.join("invocations.log");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s|%s|%s|%s|%s\\n' \"$*\" \"${{ANTIGRAVITY_LAUNCH_TEST-}}\" \"${{ANTIGRAVITY_RUN_TEST-}}\" \"${{GEMINI_HOME-}}\" \"${{BROWSER-}}\" >> '{}'\ncase \"$*\" in\n*--login*)\n  printf '%s\\n' 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake' >&2\n  exec sleep 30 ;;\nesac\nexec '{}' \"$@\"\n",
            log.display(),
            fixture().display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    wrapper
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

fn user_env() -> AgentLaunch {
    with_env(
        &[
            ("ANTIGRAVITY_LAUNCH_TEST", "configured"),
            ("ANTIGRAVITY_RUN_TEST", "configured"),
            ("GEMINI_HOME", "/user/gemini"),
            ("BROWSER", "user-browser"),
        ],
        &[],
    )
}

fn request(cwd: &Path, env: BTreeMap<String, String>) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: "hi".into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: cwd.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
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

#[tokio::test(flavor = "current_thread")]
async fn configured_env_reaches_a_run_and_zeron_and_run_env_win() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("gemini");
    std::fs::create_dir_all(&home).unwrap();
    agent_launch::set(HarnessId::Antigravity, user_env());
    let harness = AcpHarness::antigravity().with_executable(write_wrapper(dir.path()));
    let env = BTreeMap::from([
        ("GEMINI_HOME".to_string(), home.display().to_string()),
        ("ANTIGRAVITY_RUN_TEST".to_string(), "run".to_string()),
    ]);
    let (controls, _steer) = controls();
    let stream = harness
        .run(request(dir.path(), env), controls)
        .await
        .expect("run starts");
    tokio::time::timeout(Duration::from_secs(10), stream.for_each(|_| async {}))
        .await
        .expect("run finished in time");
    let invocations = invocations(dir.path());
    let first = invocations.first().expect("the agent was started");
    assert_eq!(first[1..3], ["configured", "run"]);
    assert_ne!(first[3], "/user/gemini");
    assert!(first[3].ends_with("gemini"), "{first:?}");
    assert_ne!(first[4], "user-browser");
}

#[tokio::test(flavor = "current_thread")]
async fn the_paste_login_gets_the_configured_env_and_zeron_env_wins() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("gemini");
    std::fs::create_dir_all(&home).unwrap();
    agent_launch::set(HarnessId::Antigravity, user_env());
    let harness = AcpHarness::antigravity().with_executable(write_wrapper(dir.path()));
    let login = harness.start_antigravity_paste_login(&home).await.unwrap();
    drop(login);
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1, "{invocations:?}");
    let login = &invocations[0];
    assert!(login[0].contains("--login"), "{login:?}");
    assert_eq!(login[1..3], ["configured", "configured"]);
    assert_ne!(login[3], "/user/gemini");
    assert!(login[3].ends_with("gemini"), "{login:?}");
    assert_ne!(login[4], "user-browser");
}
