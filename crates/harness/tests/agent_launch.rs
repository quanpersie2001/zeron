//! What every agent does with its launch settings. Claude's and Codex's own
//! cases are in `agent_launch_claude.rs` and `agent_launch_codex.rs`.
#![cfg(unix)]

use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::agent_launch::{self, AgentLaunch};
use zeron_harness::{
    AcpHarness, CancellationToken, ClaudeHarness, CodexHarness, CursorHarness, Harness,
    MuseHarness, OpencodeHarness, PiHarness, RunControls,
};
use zeron_proto::{AgentEvent, HarnessId, RunRequest, SandboxLevel};

const SECRET: &str = "launch-secret-value-4b8e1f";

struct Agent {
    id: HarnessId,
    /// The name in Settings, for agents with a binary setting.
    label: Option<&'static str>,
    /// The variable that names the binary when Settings doesn't.
    executable: &'static str,
    takes_args: bool,
}

const fn agent(
    id: HarnessId,
    label: Option<&'static str>,
    executable: &'static str,
    takes_args: bool,
) -> Agent {
    Agent {
        id,
        label,
        executable,
        takes_args,
    }
}

const AGENTS: &[Agent] = &[
    agent(HarnessId::ClaudeCode, Some("Claude Code"), "CLAUDE_CODE_EXECUTABLE", true),
    agent(HarnessId::Codex, Some("Codex"), "CODEX_EXECUTABLE", true),
    agent(HarnessId::Pi, Some("Pi"), "PI_EXECUTABLE", true),
    agent(HarnessId::Fx, Some("fx"), "FX_EXECUTABLE", true),
    agent(HarnessId::Devin, Some("Devin"), "DEVIN_EXECUTABLE", true),
    agent(HarnessId::Grok, Some("Grok"), "GROK_EXECUTABLE", true),
    agent(HarnessId::Muse, Some("Muse Code"), "MUSE_EXECUTABLE", true),
    agent(HarnessId::Opencode, Some("OpenCode"), "OPENCODE_EXECUTABLE", true),
    agent(HarnessId::Cursor, None, "CURSOR_SDK_SHIM_EXECUTABLE", false),
    agent(HarnessId::Antigravity, None, "ANTIGRAVITY_ACP_EXECUTABLE", false),
];

/// A stand-in for any agent: it notes how it was started, then fails and prints
/// the secret it was given.
fn script(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let path = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    std::fs::write(
        &path,
        format!(
            r#"#!/bin/sh
[ "$1" = "--version" ] && echo "codex-cli 99.0.0" && exit 0
printf 'argv=%s\nshared=%s\nsetting=%s\n' "$*" "${{ZERON_T_SHARED-}}" "${{ZERON_T_SETTING-}}" >> '{}'
echo "agent could not start: ${{ZERON_T_SECRET-}}" >&2
exit 3
"#,
            log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    (path, log)
}

fn harness(id: HarnessId, dir: &Path, executable: Option<&Path>) -> Box<dyn Harness> {
    let short = Duration::from_millis(100);
    macro_rules! build {
        ($harness:expr) => {{
            let harness = $harness;
            match executable {
                Some(path) => Box::new(harness.with_executable(path.to_path_buf())),
                None => Box::new(harness),
            }
        }};
    }
    match id {
        HarnessId::ClaudeCode => build!(ClaudeHarness::new()),
        HarnessId::Codex => build!(CodexHarness::new().with_graces(short, short)),
        HarnessId::Pi => build!(
            PiHarness::new()
                .with_agent_dir(dir.join("agent"))
                .with_session_store(dir.join("index"))
        ),
        HarnessId::Fx => build!(AcpHarness::fx().with_graces(short, short)),
        HarnessId::Devin => build!(AcpHarness::devin().with_graces(short, short)),
        HarnessId::Grok => build!(AcpHarness::grok().with_graces(short, short)),
        HarnessId::Muse => build!(MuseHarness::new().with_graces(short, short)),
        HarnessId::Opencode => build!(OpencodeHarness::new()),
        HarnessId::Cursor => build!(CursorHarness::new()),
        _ => build!(AcpHarness::antigravity()),
    }
}

/// Runs a turn and returns what the user is told went wrong.
async fn failure(harness: &dyn Harness, dir: &Path, env: BTreeMap<String, String>) -> String {
    let (_steer, steering) = mpsc::channel(8);
    let controls = RunControls {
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
    };
    let request = RunRequest {
        mcp: None,
        prompt: "hi".into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: dir.display().to_string(),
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
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        let mut stream = match harness.run(request, controls).await {
            Ok(stream) => stream,
            Err(error) => return error.to_string(),
        };
        while let Some(event) = stream.next().await {
            match event {
                Err(error) => return error.to_string(),
                Ok(AgentEvent::Done { error, .. }) => return error.unwrap_or_default(),
                Ok(_) => {}
            }
        }
        String::new()
    })
    .await
    .expect("the turn ends")
}

fn read(log: &Path) -> String {
    std::fs::read_to_string(log).unwrap_or_default()
}

#[tokio::test(flavor = "current_thread")]
async fn every_agent_starts_the_way_its_settings_say() {
    let root = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("HOME", root.path());
        std::env::set_var("ZERON_NO_LOGIN_SHELL", "1");
        std::env::set_var("ZERON_ADAPTERS_DIR", root.path().join("adapters"));
    }
    for agent in AGENTS {
        let id = agent.id;
        let dir = root.path().join(id.as_str());
        std::fs::create_dir_all(dir.join("gemini")).unwrap();
        let (configured, configured_log) = script(&dir, "configured");
        let (found, found_log) = script(&dir, "found");
        unsafe { std::env::set_var(agent.executable, &found) };
        let launch = AgentLaunch {
            binary: agent.label.map(|_| configured.clone()),
            args: if agent.takes_args {
                vec!["--zeron-test-flag".into(), "last".into()]
            } else {
                Vec::new()
            },
            env: [
                ("ZERON_T_SETTING", "from-settings"),
                ("ZERON_T_SHARED", "from-settings"),
                ("ZERON_T_SECRET", SECRET),
            ]
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
            secrets: BTreeSet::from(["ZERON_T_SECRET".to_owned()]),
            options: Default::default(),
        };
        agent_launch::set(id, launch);
        // Agents without a binary setting are pointed at the script directly.
        let direct = agent.label.is_none().then_some(configured.as_path());
        let mut request_env =
            BTreeMap::from([("ZERON_T_SHARED".to_owned(), "from-request".to_owned())]);
        if id == HarnessId::Antigravity {
            let home = dir.join("gemini").display().to_string();
            request_env.insert("GEMINI_HOME".into(), home);
        }

        let error = failure(&*harness(id, &dir, direct), &dir, request_env).await;
        let log = read(&configured_log);
        assert!(log.contains("setting=from-settings"), "{id:?}: {log} {error}");
        assert!(log.contains("shared=from-request"), "{id:?}: {log}");
        assert!(!error.contains(SECRET), "{id:?}: {error}");
        // Muse ends such a turn without a message; its own file covers its errors.
        assert!(id == HarnessId::Muse || error.contains("[redacted]"), "{id:?}: {error}");
        assert!(read(&found_log).is_empty(), "{id:?}");
        if agent.takes_args {
            assert!(
                log.lines().any(|line| line.ends_with("--zeron-test-flag last")),
                "{id:?}: {log}"
            );
        }

        if let Some(label) = agent.label {
            let missing = dir.join("missing");
            agent_launch::set(
                id,
                AgentLaunch {
                    binary: Some(missing.clone()),
                    ..Default::default()
                },
            );
            let error = failure(&*harness(id, &dir, None), &dir, BTreeMap::new()).await;
            let expected = format!(
                "{} can't be run. Change it in Settings › Providers › {label}.",
                missing.display()
            );
            assert!(error.contains(&expected), "{id:?}: {error}");
            assert!(read(&found_log).is_empty(), "{id:?}: no falling back");

            agent_launch::set(id, AgentLaunch::default());
            failure(&*harness(id, &dir, None), &dir, BTreeMap::new()).await;
            assert!(!read(&found_log).is_empty(), "{id:?}: clearing goes back");
        }
        agent_launch::set(id, AgentLaunch::default());
        unsafe { std::env::remove_var(agent.executable) };
    }
}
