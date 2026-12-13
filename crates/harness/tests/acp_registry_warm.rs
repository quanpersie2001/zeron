#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{AcpHarness, CancellationToken, Harness, RunControls, acp_registry as reg};
use zeron_proto::{AgentEvent, DoneStatus, RegistryAgent, RunRequest, SandboxLevel};

static ROOT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp.sh")
}

fn request(log: &Path, prompt: &str) -> RunRequest {
    let mut env = std::collections::BTreeMap::new();
    env.insert("FAKE_LAUNCH_LOG".into(), log.to_string_lossy().into_owned());
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: "/tmp".into(),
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

fn launches(log: &Path) -> usize {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("launch "))
        .count()
}

async fn warm_then_run(harness: &AcpHarness, log: &Path, change: impl FnOnce()) -> usize {
    let before = launches(log);
    harness.prewarm("chat", request(log, "")).await.unwrap();
    for _ in 0..200 {
        if launches(log) > before {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    change();
    let stream = harness
        .run_warm("chat", request(log, "scenario:happy"), controls())
        .await
        .unwrap();
    let events: Vec<AgentEvent> = tokio::time::timeout(
        Duration::from_secs(15),
        stream.map(Result::unwrap).collect(),
    )
    .await
    .unwrap();
    assert!(
        events.iter().any(|e| matches!(e, AgentEvent::Done { status: DoneStatus::Completed, .. })),
        "{events:?}"
    );
    launches(log) - before
}

#[tokio::test]
async fn a_registry_agent_reuses_its_warm_start_until_its_variables_change() {
    let _root = ROOT.lock().await;
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("/bin/sh \"{}\"", fixture().display());
    let record = reg::add_own("Warm env", &command, "WARM_MODE=plain").unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let harness = AcpHarness::registry(agent, &record.name)
        .with_graces(Duration::from_millis(100), Duration::from_millis(100));
    let log = root.path().join("launches.log");

    assert_eq!(warm_then_run(&harness, &log, || {}).await, 1, "unchanged");
    let changed = || {
        reg::set_user_env(agent, "WARM_MODE=other").unwrap();
    };
    assert_eq!(warm_then_run(&harness, &log, changed).await, 2, "changed");
    let cleared = || {
        reg::set_user_env(agent, "").unwrap();
    };
    assert_eq!(warm_then_run(&harness, &log, cleared).await, 2, "cleared");
    assert_eq!(warm_then_run(&harness, &log, || {}).await, 1, "unchanged again");
}

#[tokio::test]
async fn a_registry_agent_starts_afresh_when_its_program_or_arguments_change() {
    let _root = ROOT.lock().await;
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("/bin/sh \"{}\"", fixture().display());
    let record = reg::add_own("Warm program", &command, "").unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let harness = AcpHarness::registry(agent, &record.name)
        .with_graces(Duration::from_millis(100), Duration::from_millis(100));
    let log = root.path().join("launches.log");
    let stored = root.path().join(&record.id).join("agent.json");
    let edit = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&stored).unwrap()).unwrap();
        change(&mut json);
        std::fs::write(&stored, serde_json::to_vec(&json).unwrap()).unwrap();
    };

    assert_eq!(warm_then_run(&harness, &log, || {}).await, 1, "unchanged");
    let shell = root.path().join("sh");
    std::os::unix::fs::symlink("/bin/sh", &shell).unwrap();
    let program = || edit(&|json| json["program"] = shell.to_string_lossy().into_owned().into());
    assert_eq!(warm_then_run(&harness, &log, program).await, 2, "program changed");
    let args = || edit(&|json| json["args"].as_array_mut().unwrap().push("extra".into()));
    assert_eq!(warm_then_run(&harness, &log, args).await, 2, "arguments changed");
    assert_eq!(warm_then_run(&harness, &log, || {}).await, 1, "unchanged again");
}
