use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;

use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, SessionCommandPayload, SessionDoc, SessionMessageEntry,
    TurnMark, TurnOutcome,
};
use zeron_engine::run_journal::TurnCheckpoint;
use zeron_engine::{
    Auth, AuthConfig, AuthState, EngineCore, EngineProfile, HarnessRegistry, RunJournal,
    WorkspaceScope,
};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode,
};
use zeron_sync::DocsStore;

const CHAT: &str = "chat-recovery";
const DEVICE: &str = "dev-recovery";

type RequestLog = Arc<Mutex<Vec<RunRequest>>>;
type Script =
    Arc<dyn Fn(&RunRequest, usize) -> Result<Vec<AgentEvent>, HarnessError> + Send + Sync>;

fn run_request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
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
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn session_started(session_id: &str) -> AgentEvent {
    AgentEvent::SessionStarted {
        harness: HarnessId::Mock,
        model: "mock-1".into(),
        tools: vec![],
        cwd: "/tmp".into(),
        session_id: session_id.into(),
        assistant_message_id: "a-1".into(),
    }
}

fn completed_turn(session_id: &str, text: &str) -> Vec<AgentEvent> {
    vec![
        session_started(session_id),
        AgentEvent::TextDelta { text: text.into() },
        AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: Some(session_id.into()),
        },
    ]
}

struct ScriptedHarness {
    requests: RequestLog,
    script: Script,
}

impl ScriptedHarness {
    fn completing(requests: &RequestLog, session_id: &'static str) -> Self {
        Self {
            requests: requests.clone(),
            script: Arc::new(move |request, _| {
                Ok(completed_turn(
                    session_id,
                    &format!("ack: {}", request.prompt),
                ))
            }),
        }
    }
}

#[async_trait]
impl Harness for ScriptedHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Scripted"
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let call = {
            let mut log = self.requests.lock().unwrap();
            log.push(request.clone());
            log.len() - 1
        };
        let events = (self.script)(&request, call)?;
        Ok(futures::stream::iter(events.into_iter().map(Ok)).boxed())
    }
}

struct AsProvider {
    id: HarnessId,
    cli: Option<std::path::PathBuf>,
    script: ScriptedHarness,
}

#[async_trait]
impl Harness for AsProvider {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        self.id.as_str()
    }
    fn executable_path(&self) -> Option<std::path::PathBuf> {
        self.cli.clone()
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.script.run(request, controls).await
    }
}

struct OpenCodeRecoveryHarness {
    script: ScriptedHarness,
    discovering: Arc<std::sync::atomic::AtomicBool>,
    stall: bool,
    release: Option<Arc<tokio::sync::Notify>>,
}

#[async_trait]
impl Harness for OpenCodeRecoveryHarness {
    fn id(&self) -> HarnessId { HarnessId::Opencode }
    fn display_name(&self) -> &str { "OpenCode recovery fixture" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn commands_for(&self, _: &std::path::Path) -> Result<Vec<zeron_proto::SlashCommand>, HarnessError> {
        self.discovering.store(true, std::sync::atomic::Ordering::Release);
        if let Some(release) = &self.release {
            release.notified().await;
        }
        if self.stall {
            std::future::pending::<()>().await;
        }
        Ok(vec![zeron_proto::SlashCommand {
            name: "init".into(), description: String::new(), input_hint: None,
        }])
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.script.run(request, controls).await
    }
}

fn assemble_opencode_recovery(
    dir: &std::path::Path,
    requests: &RequestLog,
    stall: bool,
) -> (EngineCore, Arc<std::sync::atomic::AtomicBool>) {
    let discovering = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(OpenCodeRecoveryHarness {
        script: ScriptedHarness::completing(requests, "hs-after"),
        discovering: discovering.clone(),
        stall,
        release: None,
    }));
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Opencode, None).unwrap();
    core.sessions.set_ipc_port(27699);
    (core, discovering)
}

struct HoldingHarness {
    ask: bool,
    on_interrupt: OnInterrupt,
}

#[derive(Clone, Copy)]
enum OnInterrupt {
    End,
    Finish,
    Ignore,
    Fail,
}

#[async_trait]
impl Harness for HoldingHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Holding"
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        _request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let ask = self.ask;
        let on_interrupt = self.on_interrupt;
        tokio::spawn(async move {
            let _ = tx.send(Ok(session_started("hs-held")));
            let _ = tx.send(Ok(AgentEvent::TextDelta {
                text: "working on it…".into(),
            }));
            let _answer = ask.then(|| (controls.request_input)(Vec::new()));
            controls.interrupt.cancelled().await;
            match on_interrupt {
                OnInterrupt::End => drop(tx),
                OnInterrupt::Finish => {
                    let _ = tx.send(Ok(AgentEvent::Done {
                        status: DoneStatus::Completed,
                        result: None,
                        error: None,
                        session_id: Some("hs-held".into()),
                    }));
                }
                OnInterrupt::Ignore => std::future::pending::<()>().await,
                OnInterrupt::Fail => {
                    let _ = tx.send(Ok(AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some("stdin closed: Broken pipe (os error 32)".into()),
                        session_id: Some("hs-held".into()),
                    }));
                }
            }
        });
        Ok(futures::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|ev| (ev, rx)) },
        )
        .boxed())
    }
}

fn assemble(dir: &std::path::Path, harness: impl Harness + 'static) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(harness));
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    core.sessions.set_ipc_port(27699);
    core
}

fn data_dir(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let dir = tmp.path().join("data");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("device-id"), DEVICE).unwrap();
    dir
}

fn journal(dir: &std::path::Path) -> RunJournal {
    RunJournal::open(dir.join("orgs/dev-org/dev-user/journals")).unwrap()
}

fn pre_title(core: &EngineCore) {
    core.workspace
        .create_space("space-recovery", &core.device_id, "/tmp", None, false)
        .expect("create space row");
    core.workspace
        .create_chat(CHAT, Some("space-recovery"), None, None, None)
        .expect("create chat row");
    core.workspace
        .rename_chat(CHAT, "Pre-titled")
        .expect("rename chat");
}

fn queue_run(core: &EngineCore, prompt: &str, message_id: &str) {
    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: run_request(prompt),
                message_id: message_id.into(),
            },
        )
        .expect("queue run command");
}

async fn wait_for<F: FnMut() -> bool>(mut predicate: F, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn entries_now(core: &EngineCore) -> Vec<SessionMessageEntry> {
    core.doc_host
        .open(CHAT)
        .ok()
        .and_then(|h| h.doc().read_entries().ok())
        .unwrap_or_default()
}

fn complete_assistant_count(core: &EngineCore) -> usize {
    entries_now(core)
        .iter()
        .filter(|e| e.role == MessageRole::Assistant && e.status == Some(MessageStatus::Complete))
        .count()
}

fn error_notes(entry: &SessionMessageEntry) -> Vec<String> {
    entry
        .parts
        .iter()
        .filter_map(|p| match p {
            MessagePart::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn manufacture_crash(
    dir: &std::path::Path,
    prompt: &str,
    partial: Option<&str>,
    events: &[AgentEvent],
) {
    let now = now_ms();
    let store = DocsStore::open(dir.join("orgs/dev-org/dev-user")).unwrap();
    let doc = SessionDoc::init(CHAT).unwrap();
    let entry = |id: &str, role, text: &str, created_at, status| SessionMessageEntry {
        id: id.into(),
        role,
        parts: vec![MessagePart::Text {
            id: "t0".into(),
            text: text.into(),
        }],
        created_at,
        device_id: DEVICE.into(),
        status: Some(status),
        continuation_of: None,
        duration_ms: None,
        turn: None,
        context_omitted: None,
    };
    doc.push_message(&entry(
        "msg-user-1",
        MessageRole::User,
        prompt,
        now - 60_000,
        MessageStatus::Complete,
    ))
    .unwrap();
    if let Some(partial) = partial {
        doc.push_message(&entry(
            "msg-assistant-1",
            MessageRole::Assistant,
            partial,
            now - 30_000,
            MessageStatus::Streaming,
        ))
        .unwrap();
    }
    store
        .save_snapshot(CHAT, &doc.export_snapshot().unwrap())
        .unwrap();
    let journal = journal(dir);
    for event in events {
        journal.append(CHAT, event).unwrap();
    }
}

fn aborted_entry(core: &EngineCore) -> SessionMessageEntry {
    entries_now(core)
        .into_iter()
        .find(|e| e.status == Some(MessageStatus::Aborted))
        .expect("the cut-off entry stays, stamped aborted")
}

async fn settle() {
    tokio::time::sleep(Duration::from_millis(400)).await;
}

#[tokio::test]
async fn a_crash_before_any_output_resends_the_original_prompt() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(&dir, "long task", None, &[session_started("hs-crash")]);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    wait_for(
        || complete_assistant_count(&core) == 1,
        "the revived turn to complete",
    )
    .await;
    let revived = requests.lock().unwrap()[0].clone();
    assert_eq!(revived.prompt, "long task");
    assert_eq!(revived.resume.as_deref(), Some("hs-crash"));
    core.shutdown().await;
}

#[tokio::test]
async fn a_crashed_native_command_is_not_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(
        &dir,
        "/compact",
        Some("compacting…"),
        &[
            session_started("hs-crash"),
            AgentEvent::TextDelta {
                text: "compacting…".into(),
            },
        ],
    );
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    settle().await;
    assert!(
        requests.lock().unwrap().is_empty(),
        "maintenance commands are never re-run on their own"
    );
    let notes = error_notes(&aborted_entry(&core));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("engine restart") && !n.contains("resuming")),
        "{notes:?}"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn opencode_recovery_discovers_commands_after_boot_and_only_replays_text() {
    let selected = zeron_proto::invocation::Invocation::Command { name: "init".into() }.link();
    for (prompt, resumes, discovers) in [
        ("/init", false, true),
        (selected.as_str(), false, false),
        ("/unknown explain the failure", true, true),
        ("/tmp/app/main.rs panics on start", true, true),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = data_dir(&tmp);
        let mut started = session_started("hs-crash");
        if let AgentEvent::SessionStarted { harness, .. } = &mut started {
            *harness = HarnessId::Opencode;
        }
        manufacture_crash(&dir, prompt, None, &[started]);
        let requests: RequestLog = Default::default();
        let (core, discovering) = assemble_opencode_recovery(&dir, &requests, false);
        assert!(!discovering.load(std::sync::atomic::Ordering::Acquire),
            "synchronous assembly must not poll provider discovery");
        if resumes {
            wait_for(|| complete_assistant_count(&core) == 1, "OpenCode text recovery").await;
            assert_eq!(requests.lock().unwrap()[0].prompt, prompt);
        } else {
            settle().await;
            assert!(requests.lock().unwrap().is_empty(), "command replayed: {prompt}");
            assert_eq!(journal(&dir).resume_attempts(CHAT, 0), 0,
                "skipped commands must not consume automatic retries");
            let notes = error_notes(&aborted_entry(&core));
            assert!(notes.iter().any(|note| note.contains("engine restart") && !note.contains("resuming")),
                "{notes:?}");
        }
        assert_eq!(discovering.load(std::sync::atomic::Ordering::Acquire), discovers);
        core.shutdown().await;
    }
}

#[tokio::test(start_paused = true)]
async fn opencode_recovery_times_out_discovery_and_releases_the_queue() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let mut started = session_started("hs-crash");
    if let AgentEvent::SessionStarted { harness, .. } = &mut started {
        *harness = HarnessId::Opencode;
    }
    manufacture_crash(&dir, "/init", None, &[started]);
    let requests: RequestLog = Default::default();
    let (core, discovering) = assemble_opencode_recovery(&dir, &requests, true);
    assert!(!discovering.load(std::sync::atomic::Ordering::Acquire));
    wait_for(|| discovering.load(std::sync::atomic::Ordering::Acquire), "command discovery").await;
    tokio::time::advance(Duration::from_secs(11)).await;
    tokio::time::resume();
    wait_for(|| entries_now(&core).iter().any(|entry| {
        error_notes(entry).iter().any(|note| note.contains("command discovery timed out"))
    }), "bounded discovery failure").await;
    assert!(requests.lock().unwrap().is_empty());
    assert_eq!(journal(&dir).resume_attempts(CHAT, 0), 0);
    pre_title(&core);
    queue_run(&core, "continue after timeout", "msg-after-timeout");
    wait_for(|| !requests.lock().unwrap().is_empty(), "queue released after recovery timeout").await;
    assert_eq!(requests.lock().unwrap()[0].prompt, "continue after timeout");
    core.shutdown().await;
}

#[tokio::test]
async fn a_crashed_turn_that_starts_with_a_path_is_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let prompt = "/tmp/app/main.rs panics on start";
    manufacture_crash(
        &dir,
        prompt,
        Some("looking…"),
        &[
            session_started("hs-crash"),
            AgentEvent::TextDelta {
                text: "looking…".into(),
            },
        ],
    );
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    wait_for(
        || !requests.lock().unwrap().is_empty(),
        "the revived turn to reach the provider",
    )
    .await;
    let revived = requests.lock().unwrap()[0].clone();
    assert!(revived.prompt.contains("Continue where you left off"));
    assert!(revived.prompt.contains(prompt));
    core.shutdown().await;
}

#[tokio::test]
async fn a_crash_while_waiting_for_an_answer_is_not_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(
        &dir,
        "deploy it",
        Some("Which environment?"),
        &[
            session_started("hs-crash"),
            AgentEvent::TextDelta {
                text: "Which environment?".into(),
            },
            AgentEvent::InputRequested {
                request_id: "q-1".into(),
                questions: vec![],
            },
        ],
    );
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    let notes = error_notes(&aborted_entry(&core));
    assert!(
        notes.iter().any(|n| n.contains("waited for your answer")),
        "{notes:?}"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn revivals_stop_after_three_in_a_row_and_say_so() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(
        &dir,
        "long task",
        Some("partial…"),
        &[
            session_started("hs-crash"),
            AgentEvent::TextDelta {
                text: "partial…".into(),
            },
        ],
    );
    let ledger = journal(&dir);
    for _ in 0..3 {
        ledger.note_resume_attempt(CHAT, now_ms(), 0);
    }
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty(), "the loop must stop");
    let notes = error_notes(&aborted_entry(&core));
    assert!(
        notes
            .iter()
            .any(|n| n.contains("not resumed automatically")),
        "the cap says why the run did not resume: {notes:?}"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn a_message_the_user_sends_resets_the_revival_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    journal(&dir).note_resume_attempt(CHAT, now_ms(), 0);
    let requests: RequestLog = Default::default();
    let core = assemble(
        &dir,
        ScriptedHarness {
            requests: requests.clone(),
            script: Arc::new(|_, _| {
                Ok(vec![
                    session_started("hs-1"),
                    AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some("model overloaded".into()),
                        session_id: None,
                    },
                ])
            }),
        },
    );
    pre_title(&core);
    queue_run(&core, "hello", "msg-user-1");
    wait_for(
        || {
            core.sessions
                .session_status(CHAT)
                .is_some_and(|s| s.status == SessionStatus::Errored)
        },
        "the turn to end",
    )
    .await;
    assert_eq!(journal(&dir).resume_attempts(CHAT, 0), 0);
    core.shutdown().await;
}

async fn hold_a_turn(dir: &std::path::Path, ask: bool) -> EngineCore {
    let core = assemble(
        dir,
        HoldingHarness {
            ask,
            on_interrupt: OnInterrupt::End,
        },
    );
    hold_a_turn_in(core, ask).await
}

async fn hold_a_turn_in(core: EngineCore, ask: bool) -> EngineCore {
    pre_title(&core);
    queue_run(&core, "long task", "msg-user-1");
    let want = if ask {
        SessionStatus::AwaitingInput
    } else {
        SessionStatus::Working
    };
    wait_for(
        || {
            core.sessions
                .session_status(CHAT)
                .is_some_and(|s| s.status == want)
                && entries_now(&core).iter().any(|e| {
                    e.role == MessageRole::Assistant
                        && e.parts.iter().any(
                            |p| matches!(p, MessagePart::Text { text, .. } if !text.is_empty()),
                        )
                })
        },
        "the held turn to stream",
    )
    .await;
    core
}

#[tokio::test]
async fn a_turn_whose_teardown_errors_during_shutdown_is_picked_back_up() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = assemble(
        &dir,
        HoldingHarness {
            ask: false,
            on_interrupt: OnInterrupt::Fail,
        },
    );
    let core = hold_a_turn_in(core, false).await;
    core.shutdown().await;
    drop(core);

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    wait_for(
        || !requests.lock().unwrap().is_empty(),
        "the cut-off turn to be picked back up",
    )
    .await;
    {
        let log = requests.lock().unwrap();
        assert_eq!(log.len(), 1, "{log:#?}");
        assert!(log[0].prompt.contains("Continue where you left off"));
    }
    core.shutdown().await;
}

#[tokio::test]
async fn a_graceful_shutdown_mid_turn_is_picked_back_up() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn(&dir, false).await;
    core.shutdown().await;
    let notes = error_notes(&aborted_entry(&core));
    assert!(
        notes.iter().any(|n| n.contains("engine shutdown")),
        "the cut-off entry says why it ended: {notes:?}"
    );
    drop(core);

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    wait_for(
        || complete_assistant_count(&core) == 1,
        "the interrupted turn to be picked back up",
    )
    .await;
    {
        let log = requests.lock().unwrap();
        assert_eq!(log.len(), 1, "{log:#?}");
        assert!(
            log[0].prompt.contains("Continue where you left off"),
            "the session already holds the request: {:?}",
            log[0].prompt
        );
        assert!(
            log[0].prompt.contains("<request>\nlong task\n</request>"),
            "{:?}",
            log[0].prompt
        );
        assert_eq!(log[0].resume.as_deref(), Some("hs-held"));
    }
    let users: Vec<_> = entries_now(&core)
        .into_iter()
        .filter(|e| e.role == MessageRole::User)
        .collect();
    assert_eq!(users.len(), 1);
    assert!(matches!(&users[0].parts[0], MessagePart::Text { text, .. } if text == "long task"));
    core.shutdown().await;
    drop(core);

    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    settle().await;
    assert_eq!(requests.lock().unwrap().len(), 1);
    core.shutdown().await;
}

#[tokio::test]
async fn a_stopped_turn_is_not_revived_after_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn(&dir, false).await;
    assert!(
        core.sessions.interrupt(CHAT).await.unwrap(),
        "the user's Stop"
    );
    core.shutdown().await;
    drop(core);

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    settle().await;
    assert!(
        requests.lock().unwrap().is_empty(),
        "a Stop is never undone"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn a_shutdown_while_waiting_for_an_answer_is_not_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn(&dir, true).await;
    core.shutdown().await;
    drop(core);

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn a_turn_that_finishes_during_shutdown_is_not_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = assemble(
        &dir,
        HoldingHarness {
            ask: false,
            on_interrupt: OnInterrupt::Finish,
        },
    );
    let core = hold_a_turn_in(core, false).await;
    core.shutdown().await;
    drop(core);
    assert!(journal(&dir).shutdown_interrupts().unwrap().is_empty());

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    settle().await;
    assert!(
        requests.lock().unwrap().is_empty(),
        "a finished turn is not carried on"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn a_shutdown_mark_over_a_finished_turn_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(
        &dir,
        "long task",
        None,
        &completed_turn("hs-done", "all done"),
    );
    journal(&dir).note_shutdown_interrupt(CHAT, now_ms());
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    assert!(journal(&dir).shutdown_interrupts().unwrap().is_empty());
    core.shutdown().await;
}

fn assemble_signed_out(dir: &std::path::Path, scope: WorkspaceScope) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(HoldingHarness {
        ask: false,
        on_interrupt: OnInterrupt::End,
    }));
    let profile = match scope {
        WorkspaceScope::Synced => EngineProfile::synced(dir, "dev-org", "dev-user"),
        _ => EngineProfile::development(dir, "dev-org", "dev-user"),
    };
    let core =
        EngineCore::assemble_with_profile(profile, Arc::new(registry), HarnessId::Mock, None)
            .expect("engine core assembles");
    core.sessions.set_ipc_port(27699);
    let mut config = AuthConfig::new("http://127.0.0.1:9", dir.join("auth"));
    config.workos_client_id = Some("client_test".into());
    let auth = Auth::new(config);
    assert!(matches!(auth.state(), AuthState::SignedOut));
    core.set_auth(auth);
    core
}

#[tokio::test]
async fn a_shutdown_after_sign_out_is_not_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn_in(assemble_signed_out(&dir, WorkspaceScope::Synced), false).await;
    core.shutdown().await;
    drop(core);
    assert!(journal(&dir).shutdown_interrupts().unwrap().is_empty());

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn a_signed_out_local_engine_still_revives_after_shutdown() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn_in(
        assemble_signed_out(&dir, WorkspaceScope::Development),
        false,
    )
    .await;
    core.shutdown().await;
    drop(core);

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
    wait_for(
        || complete_assistant_count(&core) == 1,
        "the interrupted turn to be picked back up",
    )
    .await;
    assert_eq!(requests.lock().unwrap().len(), 1);
    core.shutdown().await;
}

fn refusing(
    requests: &RequestLog,
    kind: std::io::ErrorKind,
    failures: usize,
    cli: Option<std::path::PathBuf>,
) -> AsProvider {
    AsProvider {
        id: HarnessId::Mock,
        cli,
        script: ScriptedHarness {
            requests: requests.clone(),
            script: Arc::new(move |request, call| {
                if call < failures {
                    Err(HarnessError::Io(std::io::Error::from(kind)))
                } else {
                    Ok(completed_turn("hs-1", &format!("ack: {}", request.prompt)))
                }
            }),
        },
    }
}

#[tokio::test]
async fn a_transient_start_failure_retries_with_backoff() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let cli = tmp.path().join("mock-cli");
    std::fs::write(&cli, b"updated just now").unwrap();
    let core = assemble(
        &dir,
        refusing(
            &requests,
            std::io::ErrorKind::PermissionDenied,
            2,
            Some(cli),
        ),
    );
    pre_title(&core);
    queue_run(&core, "hello", "msg-user-1");
    wait_for(
        || complete_assistant_count(&core) == 1,
        "the retried turn to complete",
    )
    .await;
    assert_eq!(requests.lock().unwrap().len(), 3, "two retries");
    let entries = entries_now(&core);
    assert_eq!(entries.len(), 2, "one user entry, one reply: {entries:#?}");
    assert!(error_notes(&entries[1]).is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn a_refused_permission_without_a_fresh_cli_surfaces_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let cli = tmp.path().join("mock-cli");
    let file = std::fs::File::create(&cli).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(24 * 60 * 60))
        .unwrap();
    drop(file);
    let core = assemble(
        &dir,
        refusing(
            &requests,
            std::io::ErrorKind::PermissionDenied,
            usize::MAX,
            Some(cli),
        ),
    );
    pre_title(&core);
    queue_run(&core, "hello", "msg-user-1");
    wait_for(
        || {
            core.sessions
                .session_status(CHAT)
                .is_some_and(|s| s.status == SessionStatus::Errored)
        },
        "the start failure to surface",
    )
    .await;
    settle().await;
    assert_eq!(requests.lock().unwrap().len(), 1, "no retry");
    core.shutdown().await;
}

#[tokio::test]
async fn a_deterministic_start_failure_surfaces_at_once() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let core = assemble(
        &dir,
        ScriptedHarness {
            requests: requests.clone(),
            script: Arc::new(|_, _| Err(HarnessError::NotInstalled("install mock".into()))),
        },
    );
    pre_title(&core);
    queue_run(&core, "hello", "msg-user-1");
    wait_for(
        || {
            core.sessions
                .session_status(CHAT)
                .is_some_and(|s| s.status == SessionStatus::Errored)
        },
        "the start failure to surface",
    )
    .await;
    settle().await;
    assert_eq!(requests.lock().unwrap().len(), 1, "no retry");
    core.shutdown().await;
}

#[tokio::test]
async fn a_resume_the_provider_rejects_retries_in_a_fresh_session() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    {
        let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-gone"));
        pre_title(&core);
        queue_run(&core, "first", "msg-user-1");
        wait_for(|| complete_assistant_count(&core) == 1, "first turn").await;
        core.shutdown().await;
    }
    let core = assemble(
        &dir,
        ScriptedHarness {
            requests: requests.clone(),
            script: Arc::new(|request, _| {
                Ok(match &request.resume {
                    Some(id) => vec![AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some(format!(
                            "Mock exited unexpectedly (exit code 1): No conversation found with session ID: {id}"
                        )),
                        session_id: None,
                    }],
                    None => completed_turn("hs-fresh", "fresh start"),
                })
            }),
        },
    );
    queue_run(&core, "second", "msg-user-2");
    wait_for(|| complete_assistant_count(&core) == 2, "second turn").await;
    {
        let log = requests.lock().unwrap();
        assert_eq!(log.len(), 3, "{log:#?}");
        assert_eq!(log[1].resume.as_deref(), Some("hs-gone"));
        assert_eq!(log[2].resume, None, "the retry starts a fresh session");
        assert!(
            log[2].prompt.contains("<conversation>")
                && log[2].prompt.contains("first")
                && log[2].prompt.contains("ack: first")
                && log[2].prompt.ends_with("\n\nsecond"),
            "fresh retry should replay prior conversation before the current prompt: {}",
            log[2].prompt
        );
    }
    queue_run(&core, "third", "msg-user-3");
    wait_for(|| complete_assistant_count(&core) == 3, "third turn").await;
    assert_eq!(
        requests.lock().unwrap()[3].resume.as_deref(),
        Some("hs-fresh")
    );
    core.shutdown().await;
}

#[tokio::test]
async fn corrupt_session_fallback_replays_prior_history_via_turn_control() {
    struct RecoveringHarness {
        recovered_prompts: Arc<Mutex<Vec<Option<String>>>>,
    }
    #[async_trait]
    impl Harness for RecoveringHarness {
        fn id(&self) -> HarnessId {
            HarnessId::Mock
        }
        fn display_name(&self) -> &str {
            "Recovering"
        }
        fn supports_steering(&self) -> bool {
            false
        }
        fn steering_mode(&self) -> SteeringMode {
            SteeringMode::TurnBoundary
        }
        fn reasoning_levels(&self) -> &[ReasoningLevel] {
            &[ReasoningLevel::Medium]
        }
        async fn models(&self) -> Result<Vec<Model>, HarnessError> {
            Ok(vec![])
        }
        async fn run(
            &self,
            request: RunRequest,
            controls: RunControls,
        ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
            let recovered = controls.turn.take_recovery_prompt();
            self.recovered_prompts.lock().unwrap().push(recovered.clone());
            let events = if request.resume.is_some() {
                let delivered = recovered.unwrap_or(request.prompt);
                completed_turn("hs-recovered", &format!("replayed:{delivered}"))
            } else {
                completed_turn("hs-corrupt", &format!("stored:{}", request.prompt))
            };
            Ok(futures::stream::iter(events.into_iter().map(Ok)).boxed())
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let recovered_prompts: Arc<Mutex<Vec<Option<String>>>> = Default::default();
    let core = assemble(
        &dir,
        RecoveringHarness {
            recovered_prompts: recovered_prompts.clone(),
        },
    );
    pre_title(&core);
    queue_run(&core, "remember code OBSIDIAN-742", "msg-user-1");
    wait_for(|| complete_assistant_count(&core) == 1, "first turn").await;

    queue_run(&core, "what was the code?", "msg-user-2");
    wait_for(|| complete_assistant_count(&core) == 2, "recovered turn").await;

    let captured = recovered_prompts.lock().unwrap().clone();
    assert_eq!(captured.len(), 2);
    assert!(captured[0].is_none(), "initial turn has no recovery prompt");
    let replay = captured[1]
        .as_deref()
        .expect("resumed turn receives host-prepared recovery prompt");
    assert!(
        replay.contains("OBSIDIAN-742")
            && replay.contains("stored:remember code OBSIDIAN-742")
            && replay.ends_with("\n\nwhat was the code?"),
        "unexpected recovery prompt: {replay}"
    );
    let conv_section = replay.split("</conversation>").next().unwrap();
    assert!(
        !conv_section.contains("what was the code?"),
        "current prompt leaked into prior conversation: {replay}"
    );
    core.shutdown().await;
}

#[tokio::test]
async fn a_rejected_resume_in_a_switched_chat_starts_fresh_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let mock_log: RequestLog = Default::default();
    let pi_log: RequestLog = Default::default();
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(ScriptedHarness::completing(&mock_log, "hs-mock")));
    registry.register(Arc::new(AsProvider {
        id: HarnessId::Pi,
        cli: None,
        script: ScriptedHarness {
            requests: pi_log.clone(),
            script: Arc::new(|request, call| {
                Ok(match (call, request.resume.as_deref()) {
                    (0, _) => completed_turn("hs-pi", "pi answer"),
                    (_, Some("hs-pi")) => vec![AgentEvent::Done {
                        status: DoneStatus::Errored,
                        result: None,
                        error: Some("Pi exited unexpectedly: session not found: hs-pi".into()),
                        session_id: None,
                    }],
                    _ => completed_turn("hs-pi-2", "pi again"),
                })
            }),
        },
    }));
    let core = EngineCore::assemble(&dir, Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    pre_title(&core);
    let turn = |harness, prompt: &'static str, id: &'static str, replies| {
        let core = &core;
        async move {
            core.sessions
                .dispatch(CHAT, harness, run_request(prompt), Some(id.into()))
                .await
                .unwrap();
            wait_for(|| complete_assistant_count(core) == replies, prompt).await;
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    };
    turn(HarnessId::Mock, "one", "msg-user-1", 1).await;
    turn(HarnessId::Pi, "two", "msg-user-2", 2).await;
    turn(HarnessId::Mock, "three", "msg-user-3", 3).await;
    turn(HarnessId::Pi, "four", "msg-user-4", 4).await;
    {
        let log = pi_log.lock().unwrap();
        assert_eq!(log.len(), 3, "{log:#?}");
        assert_eq!(log[1].resume.as_deref(), Some("hs-pi"));
        assert_eq!(log[2].resume, None, "the retry never resumes the dead id");
    }
    let reply = entries_now(&core).pop().unwrap();
    assert_eq!(reply.role, MessageRole::Assistant);
    let notes = error_notes(&reply);
    assert!(
        notes.iter().any(|n| n.contains("starts a new one")),
        "the reply says the session started over: {notes:?}"
    );
    turn(HarnessId::Mock, "five", "msg-user-5", 5).await;
    turn(HarnessId::Pi, "six", "msg-user-6", 6).await;
    assert_eq!(pi_log.lock().unwrap()[3].resume.as_deref(), Some("hs-pi-2"));
    core.shutdown().await;
}

#[derive(Clone, Default)]
struct DispatchGate {
    armed: Arc<std::sync::atomic::AtomicBool>,
    entered: Arc<std::sync::atomic::AtomicBool>,
    released: Arc<std::sync::atomic::AtomicBool>,
}

impl DispatchGate {
    fn arm(&self) {
        self.armed.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    fn entered(&self) -> bool {
        self.entered.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn release(&self) {
        self.released
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    fn pass(&self) {
        if self.armed.swap(false, std::sync::atomic::Ordering::SeqCst) {
            self.entered
                .store(true, std::sync::atomic::Ordering::SeqCst);
            while !self.released.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

struct GatedHarness {
    gate: DispatchGate,
    script: ScriptedHarness,
}

#[async_trait]
impl Harness for GatedHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Gated"
    }
    fn executable_path(&self) -> Option<std::path::PathBuf> {
        self.gate.pass();
        None
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let gate = self.gate.clone();
        let started = self.script.run(request, controls).await;
        if started.is_err() {
            gate.arm();
        }
        started
    }
}

#[tokio::test]
async fn a_stop_between_a_failed_start_and_its_retry_ends_the_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let gate = DispatchGate::default();
    let core = assemble(
        &dir,
        GatedHarness {
            gate: gate.clone(),
            script: ScriptedHarness {
                requests: requests.clone(),
                script: Arc::new(|request, call| {
                    if call == 0 {
                        Err(HarnessError::Io(std::io::Error::from(
                            std::io::ErrorKind::ResourceBusy,
                        )))
                    } else {
                        Ok(completed_turn("hs-1", &format!("ack: {}", request.prompt)))
                    }
                }),
            },
        },
    );
    pre_title(&core);
    queue_run(&core, "hello", "msg-user-1");
    wait_for(|| gate.entered(), "the retry to be on its way").await;
    assert!(!core.sessions.has_run(CHAT));
    core.sessions.interrupt(CHAT).await.unwrap();
    gate.release();
    settle().await;
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "the stopped turn never starts again"
    );
    assert_eq!(
        core.sessions.session_status(CHAT).map(|s| s.status),
        Some(SessionStatus::Idle)
    );
    core.shutdown().await;
}

#[tokio::test]
async fn a_shutdown_during_a_start_retry_starts_nothing_and_revives_on_boot() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let core = assemble(
        &dir,
        refusing(&requests, std::io::ErrorKind::ResourceBusy, 1, None),
    );
    pre_title(&core);
    queue_run(&core, "hello", "msg-user-1");
    wait_for(|| !requests.lock().unwrap().is_empty(), "the failed start").await;
    core.shutdown().await;
    settle().await;
    assert_eq!(
        requests.lock().unwrap().len(),
        1,
        "nothing starts during shutdown"
    );
    drop(core);

    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-1"));
    wait_for(
        || complete_assistant_count(&core) == 1,
        "the cut-off turn to be picked back up",
    )
    .await;
    assert_eq!(requests.lock().unwrap()[0].prompt, "hello");
    core.shutdown().await;
}

#[tokio::test]
async fn a_revival_yields_to_a_message_sent_while_it_was_on_its_way() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(
        &dir,
        "long task",
        Some("partial…"),
        &[
            session_started("hs-crash"),
            AgentEvent::TextDelta {
                text: "partial…".into(),
            },
        ],
    );
    let requests: RequestLog = Default::default();
    let gate = DispatchGate::default();
    gate.arm();
    let core = assemble(
        &dir,
        GatedHarness {
            gate: gate.clone(),
            script: ScriptedHarness::completing(&requests, "hs-crash"),
        },
    );
    wait_for(|| gate.entered(), "the revival to be on its way").await;
    core.sessions
        .dispatch(
            CHAT,
            HarnessId::Mock,
            run_request("something else"),
            Some("msg-user-2".into()),
        )
        .await
        .unwrap();
    wait_for(
        || !requests.lock().unwrap().is_empty(),
        "the new message to reach the provider",
    )
    .await;
    gate.release();
    settle().await;
    let log = requests.lock().unwrap().clone();
    assert_eq!(
        log.len(),
        1,
        "the old turn is not delivered again: {log:#?}"
    );
    assert_eq!(log[0].prompt, "something else");
    core.shutdown().await;
}

#[test]
fn a_sign_out_shutdown_that_dies_midway_revives_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    {
        let engine = tokio::runtime::Runtime::new().unwrap();
        engine.block_on(async {
            let core = assemble(
                &dir,
                HoldingHarness {
                    ask: false,
                    on_interrupt: OnInterrupt::Ignore,
                },
            );
            let core = hold_a_turn_in(core, false).await;
            core.sessions.forgo_revival();
            let sessions = core.sessions.clone();
            tokio::spawn(async move { sessions.shutdown().await });
            tokio::time::sleep(Duration::from_millis(200)).await;
            core.doc_host.flush_all();
            drop(core);
        });
        engine.shutdown_timeout(Duration::from_millis(100));
    }
    assert!(
        journal(&dir)
            .stale_sessions()
            .unwrap()
            .contains(&CHAT.to_string()),
        "the journal reads like a crash"
    );

    let engine = tokio::runtime::Runtime::new().unwrap();
    engine.block_on(async {
        let requests: RequestLog = Default::default();
        let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
        settle().await;
        assert!(
            requests.lock().unwrap().is_empty(),
            "a sign-out is never undone"
        );
        core.shutdown().await;
    });
}

#[test]
fn a_stop_the_engine_dies_before_settling_is_not_revived() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    {
        let engine = tokio::runtime::Runtime::new().unwrap();
        engine.block_on(async {
            let core = assemble(
                &dir,
                HoldingHarness {
                    ask: false,
                    on_interrupt: OnInterrupt::Ignore,
                },
            );
            let core = hold_a_turn_in(core, false).await;
            let sessions = core.sessions.clone();
            tokio::spawn(async move { sessions.interrupt(CHAT).await });
            tokio::time::sleep(Duration::from_millis(200)).await;
            core.doc_host.flush_all();
            drop(core);
        });
        engine.shutdown_timeout(Duration::from_millis(100));
    }
    assert!(
        journal(&dir)
            .stale_sessions()
            .unwrap()
            .contains(&CHAT.to_string()),
        "the journal reads like a crash"
    );

    let engine = tokio::runtime::Runtime::new().unwrap();
    engine.block_on(async {
        let requests: RequestLog = Default::default();
        let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-held"));
        settle().await;
        assert!(
            requests.lock().unwrap().is_empty(),
            "a Stop is never undone"
        );
        core.shutdown().await;
    });
}

#[tokio::test]
async fn a_durable_opener_cannot_repeat_its_own_done_before_document_settlement() {
    for status in [DoneStatus::Completed, DoneStatus::Interrupted, DoneStatus::Errored] {
        // Crash after Done, after finishing the reply, or after its turn mark.
        for stage in 0..3 {
            let tmp = tempfile::tempdir().unwrap();
            let dir = data_dir(&tmp);
            manufacture_crash(&dir, "already ended", Some("saved output"), &[session_started("hs-ended")]);
            let run_journal = journal(&dir);
            run_journal.note_turn_opener(CHAT, "msg-user-1");
            if status == DoneStatus::Interrupted { run_journal.note_user_stop(CHAT); }
            run_journal.append(CHAT, &AgentEvent::Done {
                status, result: None, error: None, session_id: Some("hs-ended".into()),
            }).unwrap();
            if stage == 1 { run_journal.note_shutdown_interrupt(CHAT, now_ms()); }
            // Publishing Done clears Stop before the document is settled.
            run_journal.clear_user_stop(CHAT);
            // A trailing usage update must not hide the terminal event.
            run_journal.append(CHAT, &AgentEvent::Usage { input_tokens: 1, output_tokens: 1 }).unwrap();
            drop(run_journal);
            let outcome = match status {
                DoneStatus::Completed => TurnOutcome::Completed,
                DoneStatus::Interrupted => TurnOutcome::Interrupted,
                DoneStatus::Errored => TurnOutcome::Errored,
            };
            if stage > 0 {
                let store = DocsStore::open(dir.join("orgs/dev-org/dev-user")).unwrap();
                let doc = SessionDoc::init(CHAT).unwrap();
                doc.import(&store.load_snapshot(CHAT).unwrap().unwrap()).unwrap();
                doc.set_message_status("msg-assistant-1", match status {
                    DoneStatus::Interrupted => MessageStatus::Aborted,
                    _ => MessageStatus::Complete,
                }).unwrap();
                if stage == 2 {
                    doc.set_turn_mark("msg-assistant-1", &TurnMark { opened_by: "msg-user-1".into(), outcome }).unwrap();
                }
                store.save_snapshot(CHAT, &doc.export_snapshot().unwrap()).unwrap();
            }

            let requests: RequestLog = Default::default();
            let core = assemble(&dir, ScriptedHarness::completing(&requests, "must-not-run"));
            settle().await;
            assert!(requests.lock().unwrap().is_empty(), "{status:?}, settlement stage {stage}");
            let entries = entries_now(&core);
            assert_eq!(entries.len(), 2);
            let reply = entries.iter().find(|entry| entry.id == "msg-assistant-1").unwrap();
            assert_eq!(reply.turn, Some(TurnMark { opened_by: "msg-user-1".into(), outcome }));
            assert_ne!(reply.status, Some(MessageStatus::Streaming));
            assert_eq!(journal(&dir).turn_opener(CHAT), None);
            assert_eq!(journal(&dir).resume_attempts(CHAT, 0), 0);
            assert_eq!(core.sessions.recover_stale().unwrap(), 0);
            core.shutdown().await;
        }
    }
}

#[tokio::test]
async fn an_opener_with_its_own_shutdown_done_remains_resumable() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    manufacture_crash(&dir, "unfinished shutdown task", Some("saved output"), &[
        session_started("hs-shutdown"),
        AgentEvent::TextDelta { text: "saved output".into() },
    ]);
    let run_journal = journal(&dir);
    run_journal.note_turn_opener(CHAT, "msg-user-1");
    run_journal.note_shutdown_interrupt(CHAT, now_ms());
    run_journal.append(CHAT, &AgentEvent::Done {
        status: DoneStatus::Interrupted, result: None,
        error: Some("Run interrupted by engine shutdown".into()),
        session_id: Some("hs-shutdown".into()),
    }).unwrap();
    drop(run_journal);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    wait_for(|| complete_assistant_count(&core) == 1, "shutdown opener recovery").await;
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(journal(&dir).turn_opener(CHAT), None);
    core.shutdown().await;
}

fn manufacture_promoted_turn(dir: &std::path::Path, opened_by: &str, steered: bool) -> SessionMessageEntry {
    let store = DocsStore::open(dir.join("orgs/dev-org/dev-user")).unwrap();
    let doc = SessionDoc::init(CHAT).unwrap();
    let mut previous = None;
    for (id, role) in [("u1", MessageRole::User), ("u2", MessageRole::User), ("a1", MessageRole::Assistant)] {
        let entry = SessionMessageEntry {
            id: id.into(), role,
            parts: vec![MessagePart::Text { id: format!("{id}-text"), text: id.into() }],
            created_at: now_ms() - 60_000, device_id: DEVICE.into(),
            status: Some(MessageStatus::Complete), continuation_of: None,
            duration_ms: None, context_omitted: None,
            turn: (id == "a1").then(|| TurnMark { opened_by: "u1".into(), outcome: TurnOutcome::Completed }),
        };
        doc.push_message(&entry).unwrap();
        if id == "a1" { previous = Some(entry); }
    }
    store.save_snapshot(CHAT, &doc.export_snapshot().unwrap()).unwrap();
    let journal = journal(dir);
    if opened_by == "u1" { journal.note_turn_opener(CHAT, opened_by); }
    for event in completed_turn("hs-previous", "a1") {
        journal.append(CHAT, &event).unwrap();
    }
    journal.note_checkpoint(CHAT, &TurnCheckpoint {
        entry_id: "a1".into(), harness: HarnessId::Mock,
        session_id: "hs-previous".into(), cwd: "/tmp".into(), checkpoint: "previous-checkpoint".into(),
    }).unwrap();
    if opened_by != "u1" { journal.note_turn_opener(CHAT, opened_by); }
    if steered {
        journal.append(CHAT, &AgentEvent::Steered {
            assistant_message_id: None, next_assistant_message_id: Some("a2".into()),
        }).unwrap();
    }
    previous.unwrap()
}

#[tokio::test]
async fn a_promoted_opener_before_the_previous_mark_is_recovered() {
    for steered in [false, true] {
        for auto_resume in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = data_dir(&tmp);
            let previous = manufacture_promoted_turn(&dir, "u2", steered);
            if !auto_resume { journal(&dir).note_user_stop(CHAT); }
            let requests: RequestLog = Default::default();
            let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
            let entries = entries_now(&core);
            assert_eq!(entries.iter().find(|e| e.id == "a1"), Some(&previous));
            let interrupted = entries.iter().find(|e| e.id == "u2-interrupted").unwrap();
            assert_eq!(interrupted.status, Some(MessageStatus::Aborted));
            assert_eq!(interrupted.turn, Some(TurnMark { opened_by: "u2".into(), outcome: TurnOutcome::Interrupted }));
            assert_eq!(journal(&dir).turn_opener(CHAT), None);
            assert_eq!(journal(&dir).checkpoint(CHAT, "a1").unwrap().unwrap().checkpoint, "previous-checkpoint");
            if auto_resume {
                wait_for(|| complete_assistant_count(&core) == 2, "the promoted turn to resume").await;
                let log = requests.lock().unwrap();
                assert_eq!(log.len(), 1);
                assert_eq!(log[0].prompt, "u2", "the previous reply did not answer this opener");
            } else {
                settle().await;
                assert!(requests.lock().unwrap().is_empty());
            }
            assert_eq!(entries_now(&core).iter().find(|e| e.id == "a1"), Some(&previous));
            assert_eq!(core.sessions.recover_stale().unwrap(), 0);
            core.shutdown().await;
        }
    }
}

#[tokio::test]
async fn a_settled_durable_opener_does_not_reopen_its_marked_reply() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let previous = manufacture_promoted_turn(&dir, "u1", false);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    let entries = entries_now(&core);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries.last(), Some(&previous));
    assert_eq!(journal(&dir).turn_opener(CHAT), None);
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    core.shutdown().await;
}

#[tokio::test]
async fn a_promoted_opener_that_finishes_without_output_keeps_the_previous_mark() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let previous = manufacture_promoted_turn(&dir, "u2", false);
    journal(&dir).append(CHAT, &AgentEvent::Done {
        status: DoneStatus::Interrupted, result: None, error: None, session_id: None,
    }).unwrap();
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "must-not-run"));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    let entries = entries_now(&core);
    assert_eq!(entries.iter().find(|entry| entry.id == "a1"), Some(&previous));
    assert_eq!(entries.iter().find(|entry| entry.id == "u2").unwrap().turn,
        Some(TurnMark { opened_by: "u2".into(), outcome: TurnOutcome::Interrupted }));
    assert_eq!(journal(&dir).turn_opener(CHAT), None);
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    core.shutdown().await;
}

#[tokio::test]
async fn a_continuation_opener_after_done_is_not_settled_by_its_previous_mark() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let previous = manufacture_promoted_turn(&dir, "u1", false);
    let run_journal = journal(&dir);
    run_journal.note_turn_opener(CHAT, "u1");
    run_journal.note_user_stop(CHAT);
    drop(run_journal);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "must-not-run"));
    let entries = entries_now(&core);
    assert_eq!(entries.iter().find(|entry| entry.id == "a1"), Some(&previous));
    assert_eq!(entries.iter().find(|entry| entry.id == "u1-interrupted").unwrap().turn,
        Some(TurnMark { opened_by: "u1".into(), outcome: TurnOutcome::Interrupted }));
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    assert_eq!(journal(&dir).turn_opener(CHAT), None);
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    core.shutdown().await;
}

#[tokio::test]
async fn legacy_opener_files_keep_promoted_and_settled_recovery_behavior() {
    for opened_by in ["u1", "u2"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = data_dir(&tmp);
        let previous = manufacture_promoted_turn(&dir, opened_by, false);
        std::fs::write(dir.join("orgs/dev-org/dev-user/journals").join(format!("{CHAT}.turn-opener")), opened_by).unwrap();
        let requests: RequestLog = Default::default();
        let core = assemble(&dir, ScriptedHarness::completing(&requests, "hs-after"));
        if opened_by == "u2" {
            wait_for(|| complete_assistant_count(&core) == 2, "legacy promoted opener recovery").await;
            assert_eq!(requests.lock().unwrap()[0].prompt, "u2");
        } else {
            settle().await;
            assert!(requests.lock().unwrap().is_empty());
        }
        assert_eq!(entries_now(&core).iter().find(|entry| entry.id == "a1"), Some(&previous));
        assert_eq!(journal(&dir).turn_opener(CHAT), None);
        assert_eq!(core.sessions.recover_stale().unwrap(), 0);
        core.shutdown().await;
    }
}

#[tokio::test]
async fn a_former_host_leaves_promoted_recovery_and_harness_session_untouched() {
    for stopped in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = data_dir(&tmp);
        let requests: RequestLog = Default::default();
        let core = assemble(&dir, ScriptedHarness::completing(&requests, "unused"));
        pre_title(&core);
        core.workspace.set_chat_host(CHAT, "device-b").unwrap();
        core.workspace.set_chat_harness_session(CHAT, "hs-on-b", "/remote", Some(HarnessId::Mock));
        core.shutdown().await;
        drop(core);
        manufacture_promoted_turn(&dir, "u2", false);
        if stopped { journal(&dir).note_user_stop(CHAT); }
        journal(&dir).note_shutdown_interrupt(CHAT, now_ms());
        let before: Vec<_> = ["jsonl", "turn-opener", "stopped", "shutdown", "checkpoints"]
            .into_iter().filter(|ext| stopped || *ext != "stopped")
            .map(|ext| (ext, std::fs::read(artifact_path(&dir, CHAT, ext)).unwrap())).collect();
        let core = assemble(&dir, ScriptedHarness::completing(&requests, "must-not-run"));
        // Read disk directly: entries_now opens a handle itself and would make
        // the no-recovery-handle assertion below fail because of the fixture.
        let stored_entries = || {
            let doc = SessionDoc::init(CHAT).unwrap();
            doc.import(&core.doc_host.store().load_snapshot(CHAT).unwrap().unwrap()).unwrap();
            doc.read_entries().unwrap()
        };
        let entries = stored_entries();
        settle().await;
        assert!(requests.lock().unwrap().is_empty());
        assert_eq!(core.sessions.recover_stale().unwrap(), 0);
        assert_eq!(stored_entries(), entries);
        assert_eq!(entries.len(), 3);
        assert_eq!(core.workspace.chat_harness_session(CHAT).unwrap().session_id, "hs-on-b");
        assert!(!core.doc_host.sync_statuses().iter().any(|(chat, _)| chat == CHAT));
        for (ext, bytes) in before {
            assert_eq!(std::fs::read(artifact_path(&dir, CHAT, ext)).unwrap(), bytes, "{ext}");
        }
        core.shutdown().await;
    }
}

#[tokio::test]
async fn recovery_rechecks_the_host_after_async_command_preparation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let mut started = session_started("hs-before");
    if let AgentEvent::SessionStarted { harness, .. } = &mut started {
        *harness = HarnessId::Opencode;
    }
    manufacture_crash(&dir, "/custom unfinished", Some("partial"), &[started]);
    let discovering = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let release = Arc::new(tokio::sync::Notify::new());
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(OpenCodeRecoveryHarness {
        script: ScriptedHarness::completing(&requests, "must-not-run"),
        discovering: discovering.clone(), stall: false, release: Some(release.clone()),
    }));
    let core = EngineCore::assemble(&dir, Arc::new(registry), HarnessId::Opencode, None).unwrap();
    core.sessions.set_ipc_port(27699);
    pre_title(&core);
    wait_for(|| discovering.load(std::sync::atomic::Ordering::Acquire), "command preparation").await;
    core.workspace.set_chat_host(CHAT, "device-b").unwrap();
    let entries = entries_now(&core);
    let events = journal(&dir).replay(CHAT, 0).unwrap();
    release.notify_one();
    settle().await;
    assert!(requests.lock().unwrap().is_empty());
    assert!(!core.sessions.has_run(CHAT));
    assert_eq!(entries_now(&core), entries);
    assert_eq!(journal(&dir).replay(CHAT, 0).unwrap(), events);
    core.shutdown().await;
}

struct RecoveryFifoHarness {
    received: Arc<Mutex<Vec<(Option<String>, String)>>>,
}

#[async_trait]
impl Harness for RecoveryFifoHarness {
    fn id(&self) -> HarnessId { HarnessId::Mock }
    fn display_name(&self) -> &str { "Recovery FIFO" }
    fn supports_steering(&self) -> bool { true }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn run(
        &self, request: RunRequest, mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.received.lock().unwrap().push((None, request.prompt.clone()));
        let mut events = completed_turn("hs-fifo", &request.prompt);
        while let Ok(steer) = controls.steering.try_recv() {
            self.received.lock().unwrap().push((steer.message_id, steer.prompt.clone()));
            events.push(AgentEvent::Steered {
                assistant_message_id: None, next_assistant_message_id: None,
            });
            events.push(AgentEvent::TextDelta { text: steer.prompt });
            events.push(AgentEvent::Done {
                status: DoneStatus::Completed, result: None, error: None, session_id: None,
            });
        }
        Ok(futures::stream::iter(events.into_iter().map(Ok)).boxed())
    }
}

#[tokio::test]
async fn a_promoted_opener_restores_only_its_unconfirmed_fifo_suffix_once() {
    for confirmations in 0usize..=3 {
        let tmp = tempfile::tempdir().unwrap();
        let dir = data_dir(&tmp);
        let previous = manufacture_promoted_turn(&dir, "u2", false);
        let store = DocsStore::open(dir.join("orgs/dev-org/dev-user")).unwrap();
        let doc = SessionDoc::init(CHAT).unwrap();
        doc.import(&store.load_snapshot(CHAT).unwrap().unwrap()).unwrap();
        for id in ["u3", "u4"] {
            let mut entry = previous.clone();
            entry.id = id.into();
            entry.role = MessageRole::User;
            entry.turn = None;
            entry.parts = vec![MessagePart::Text { id: format!("{id}-text"), text: id.into() }];
            doc.insert_message_before_last(1, &entry).unwrap();
        }
        store.save_snapshot(CHAT, &doc.export_snapshot().unwrap()).unwrap();
        for receipt in 0..confirmations {
            journal(&dir).append(CHAT, &AgentEvent::Steered {
                assistant_message_id: None, next_assistant_message_id: None,
            }).unwrap();
            if receipt == 0 {
                // Production confirms the promoted opener by rewriting its
                // boundary after the first receipt has been published.
                journal(&dir).note_turn_opener(CHAT, "u2");
            }
        }
        let received = Arc::new(Mutex::new(Vec::new()));
        let core = assemble(&dir, RecoveryFifoHarness { received: received.clone() });
        let mut expected = vec![(None, "u2".into())];
        expected.extend(["u3", "u4"].into_iter().skip(confirmations.saturating_sub(1))
            .map(|id| (Some(id.into()), id.into())));
        wait_for(|| received.lock().unwrap().len() == expected.len(), "FIFO recovery").await;
        settle().await;
        assert_eq!(*received.lock().unwrap(), expected, "{confirmations} confirmed steers");
        assert_eq!(entries_now(&core).iter().find(|entry| entry.id == "a1"), Some(&previous));
        assert_eq!(core.sessions.recover_stale().unwrap(), 0);
        settle().await;
        assert_eq!(*received.lock().unwrap(), expected);
        core.shutdown().await;
    }
}

const ARTIFACT_EXTENSIONS: &[&str] = &[
    "jsonl", "tool-policy", "resume", "shutdown", "stopped", "checkpoints", "turn-opener",
];

fn artifact_path(dir: &std::path::Path, chat_id: &str, ext: &str) -> std::path::PathBuf {
    dir.join("orgs/dev-org/dev-user/journals").join(format!("{chat_id}.{ext}"))
}

fn seed_artifacts(dir: &std::path::Path, chat_id: &str) {
    let journal = journal(dir);
    journal.append(chat_id, &AgentEvent::Done {
        status: DoneStatus::Completed, result: None, error: None, session_id: None,
    }).unwrap();
    for ext in &ARTIFACT_EXTENSIONS[1..] {
        std::fs::write(artifact_path(dir, chat_id, ext), b"artifact").unwrap();
    }
}

fn artifacts_gone(dir: &std::path::Path, chat_id: &str) -> bool {
    ARTIFACT_EXTENSIONS.iter().all(|ext| !artifact_path(dir, chat_id, ext).exists())
}

#[tokio::test]
async fn deleting_a_chat_cleans_its_and_its_childs_journals_without_waiting_for_the_watcher() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "unused"));
    pre_title(&core);
    core.workspace.create_chat_with_parent("child", Some("space-recovery"), None, None, None, Some(CHAT.into())).unwrap();
    for id in [CHAT, "child"] { seed_artifacts(&dir, id); }
    zeron_rpc::memory_client(core.rpc_service()).call(
        zeron_rpc::methods::MUTATE,
        serde_json::json!({"op": "deleteChat", "chatId": CHAT}),
    ).await.unwrap();
    for id in [CHAT, "child"] {
        assert!(core.workspace.chat_deleted(id));
        assert!(artifacts_gone(&dir, id));
    }
    assert!(requests.lock().unwrap().is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn coalesced_chat_creation_and_deletion_still_clean_orphan_journals() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "unused"));
    // No yield between creation and deletion: the watcher only sees the final list.
    pre_title(&core);
    seed_artifacts(&dir, CHAT);
    core.workspace.delete_chat(CHAT).unwrap();
    wait_for(|| artifacts_gone(&dir, CHAT), "coalesced deletion cleanup").await;
    assert!(requests.lock().unwrap().is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn restart_discards_tombstoned_completed_stale_and_sidecar_only_journals() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let requests: RequestLog = Default::default();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "unused"));
    for id in ["completed", "stale", "checkpoint-only", "opener-only"] {
        core.workspace.create_chat(id, None, Some(&core.device_id), None, None).unwrap();
        core.workspace.delete_chat(id).unwrap();
    }
    core.shutdown().await;
    drop(core);
    settle().await;
    seed_artifacts(&dir, "completed");
    // A real Done with no opener tests cleanup outside stale_sessions.
    std::fs::remove_file(artifact_path(&dir, "completed", "turn-opener")).unwrap();
    journal(&dir).append("stale", &session_started("hs-stale")).unwrap();
    std::fs::write(artifact_path(&dir, "checkpoint-only", "checkpoints"), b"checkpoint").unwrap();
    std::fs::write(artifact_path(&dir, "opener-only", "turn-opener"), b"u2").unwrap();
    // An absent row is not a tombstone and must retain its artifacts.
    journal(&dir).note_checkpoint("unknown", &TurnCheckpoint {
        entry_id: "a1".into(), harness: HarnessId::Mock, session_id: "hs-unknown".into(),
        cwd: "/tmp".into(), checkpoint: "keep".into(),
    }).unwrap();
    let core = assemble(&dir, ScriptedHarness::completing(&requests, "unused"));
    for id in ["completed", "stale", "checkpoint-only", "opener-only"] {
        assert!(artifacts_gone(&dir, id));
        assert!(!core.doc_host.sync_statuses().iter().any(|(chat, _)| chat == id));
    }
    assert!(artifact_path(&dir, "unknown", "checkpoints").exists());
    assert!(requests.lock().unwrap().is_empty());
    core.shutdown().await;
}

#[tokio::test]
async fn stale_recovery_preserves_a_live_runs_opener_and_journal() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn_in(assemble(&dir, HoldingHarness { ask: false, on_interrupt: OnInterrupt::End }), false).await;
    // Recovery flushes the engine's pending events before looking for stale runs.
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    let before = journal(&dir).replay(CHAT, 0).unwrap();
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    assert!(core.sessions.has_run(CHAT));
    assert_eq!(journal(&dir).turn_opener(CHAT).as_deref(), Some("msg-user-1"));
    assert_eq!(journal(&dir).replay(CHAT, 0).unwrap(), before);
    core.shutdown().await;
}

#[tokio::test]
async fn deleting_a_live_chat_keeps_its_journal_until_the_writer_exits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = data_dir(&tmp);
    let core = hold_a_turn_in(assemble(&dir, HoldingHarness { ask: false, on_interrupt: OnInterrupt::End }), false).await;
    core.workspace.delete_chat(CHAT).unwrap();
    // Cleanup has scheduled termination, but no runtime task has yielded yet.
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    assert!(core.sessions.has_run(CHAT));
    assert!(artifact_path(&dir, CHAT, "jsonl").exists());
    assert_eq!(journal(&dir).turn_opener(CHAT).as_deref(), Some("msg-user-1"));
    wait_for(|| !core.sessions.has_run(CHAT) && artifacts_gone(&dir, CHAT), "deleted live run cleanup").await;
    settle().await;
    assert!(artifacts_gone(&dir, CHAT), "the old writer cannot recreate the journal");
    core.shutdown().await;
}
