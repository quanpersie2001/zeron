#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{AcpHarness, CancellationToken, Harness, RunControls, acp_registry as reg};
use zeron_harness::agent_launch::{self, AgentLaunch};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, RegistryAgent, RunRequest, SandboxLevel};

static ROOT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-acp.sh")
}

fn request(log: &Path, prompt: &str) -> RunRequest {
    let mut env = std::collections::BTreeMap::new();
    env.insert("FAKE_LAUNCH_LOG".into(), log.to_string_lossy().into_owned());
    env.insert("FAKE_ARGV_LOG".into(), log.with_extension("argv").to_string_lossy().into_owned());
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
    let record = reg::add_own("Warm env", &command).unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let id = HarnessId::Registry(agent);
    let with_mode = |mode: &str| AgentLaunch {
        env: [("WARM_MODE".to_owned(), mode.to_owned())].into(),
        ..Default::default()
    };
    agent_launch::set(id, with_mode("plain"));
    let harness = AcpHarness::registry(agent, &record.name)
        .with_graces(Duration::from_millis(100), Duration::from_millis(100));
    let log = root.path().join("launches.log");

    assert_eq!(warm_then_run(&harness, &log, || {}).await, 1, "unchanged");
    let changed = || {
        agent_launch::set(id, with_mode("other"));
    };
    assert_eq!(warm_then_run(&harness, &log, changed).await, 2, "changed");
    let cleared = || {
        agent_launch::set(id, AgentLaunch::default());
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
    let record = reg::add_own("Warm program", &command).unwrap();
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
    let id = HarnessId::Registry(agent);
    let configured = |args: &[&str]| AgentLaunch {
        binary: Some("/bin/sh".into()),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..Default::default()
    };
    let overridden = || agent_launch::set(id, configured(&[]));
    assert_eq!(warm_then_run(&harness, &log, overridden).await, 2, "executable override set");
    let user_args = || agent_launch::set(id, configured(&["user"]));
    assert_eq!(warm_then_run(&harness, &log, user_args).await, 2, "user arguments changed");
    let argv = std::fs::read_to_string(log.with_extension("argv")).unwrap();
    assert_eq!(argv.lines().last(), Some("argv: extra user snapshot: "));
    assert_eq!(warm_then_run(&harness, &log, || {}).await, 1, "unchanged again");
    agent_launch::set(id, AgentLaunch::default());
}

#[tokio::test]
async fn a_registry_spawn_never_mixes_two_snapshots_of_its_settings() {
    let _root = ROOT.lock().await;
    let root = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", root.path()) };
    let command = format!("/bin/sh \"{}\"", fixture().display());
    let record = reg::add_own("One snapshot", &command).unwrap();
    let agent = RegistryAgent::new(&record.id).unwrap();
    let id = HarnessId::Registry(agent);
    let settings = |arg: &str, env: &[(&str, &str)]| AgentLaunch {
        args: vec![arg.to_owned()],
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        ..Default::default()
    };
    agent_launch::set(id, settings("first", &[]));
    let harness = AcpHarness::registry(agent, &record.name)
        .with_graces(Duration::from_millis(100), Duration::from_millis(100));
    let stored = root.path().join(&record.id).join("agent.json");
    let json = std::fs::read(&stored).unwrap();
    std::fs::remove_file(&stored).unwrap();
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&stored)
            .status()
            .unwrap()
            .success()
    );
    let fifo = stored.clone();
    let served = std::thread::spawn(move || {
        use std::io::Write;
        let mut pipe = std::fs::OpenOptions::new().write(true).open(&fifo).unwrap();
        agent_launch::set(id, settings("second", &[("SNAPSHOT", "second")]));
        pipe.write_all(&json).unwrap();
        drop(pipe);
        let file = fifo.with_extension("tmp");
        std::fs::write(&file, &json).unwrap();
        std::fs::rename(&file, &fifo).unwrap();
    });
    let log = root.path().join("launches.log");
    let refused = harness.prewarm("chat", request(&log, "")).await.unwrap_err();
    served.join().unwrap();
    assert!(refused.to_string().contains("settings changed"), "{refused}");
    let argv = log.with_extension("argv");
    assert!(!argv.exists());
    harness.prewarm("chat", request(&log, "")).await.unwrap();
    for _ in 0..200 {
        if argv.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let argv = std::fs::read_to_string(argv).unwrap();
    assert_eq!(argv.lines().next(), Some("argv: second snapshot: second"));
    agent_launch::set(id, AgentLaunch::default());
}