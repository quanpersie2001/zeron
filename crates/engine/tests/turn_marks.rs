use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;
use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, SessionDoc, SessionMessageEntry, TurnMark, TurnOutcome,
};
use zeron_engine::{EngineCore, HarnessRegistry, RunJournal};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel, SessionStatus,
    SteeringMode,
};
use zeron_sync::DocsStore;

const CHAT: &str = "turn-marks";
const DEVICE: &str = "turn-device";

#[derive(Default)]
struct Stage {
    events: Mutex<Option<mpsc::UnboundedSender<Result<AgentEvent, HarnessError>>>>,
    steers: Mutex<Vec<String>>,
}

impl Stage {
    fn send(&self, event: AgentEvent) {
        self.events
            .lock().unwrap()
            .as_ref().unwrap()
            .send(Ok(event)).unwrap();
    }
}

struct Agent(Arc<Stage>);

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Turn marks"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn deterministic_turn_end(&self) -> bool {
        true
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
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let (tx, rx) = mpsc::unbounded_channel();
        *self.0.events.lock().unwrap() = Some(tx.clone());
        let stage = self.0.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => {
                        let _ = tx.send(Ok(done(DoneStatus::Interrupted)));
                        return;
                    }
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        stage.steers.lock().unwrap().push(steer.message_id.unwrap());
                    }
                }
            }
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|event| (event, rx)) }).boxed())
    }
}

struct TransientStart(Arc<tokio::sync::Notify>);

#[async_trait]
impl Harness for TransientStart {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Transient start"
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
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.0.notify_one();
        Err(HarnessError::Io(std::io::Error::from(std::io::ErrorKind::ResourceBusy)))
    }
}

fn transient_start() -> (tempfile::TempDir, EngineCore, Arc<tokio::sync::Notify>) {
    let dir = tempfile::tempdir().unwrap();
    let failed = Arc::new(tokio::sync::Notify::new());
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(TransientStart(failed.clone())));
    let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.sessions.set_ipc_port(27699);
    (dir, core, failed)
}

fn request() -> RunRequest {
    RunRequest {
        prompt: "work".into(),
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
        mcp: None,
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

fn done(status: DoneStatus) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error: None,
        session_id: Some("provider".into()),
    }
}

fn started() -> AgentEvent {
    AgentEvent::SessionStarted {
        harness: HarnessId::Mock,
        model: "mock".into(),
        tools: Vec::new(),
        cwd: "/tmp".into(),
        session_id: "provider".into(),
        assistant_message_id: "provider-a".into(),
    }
}

fn steered() -> AgentEvent {
    AgentEvent::Steered {
        assistant_message_id: None,
        next_assistant_message_id: Some("a2".into()),
    }
}

fn text(text: &str) -> AgentEvent {
    AgentEvent::TextDelta { text: text.into() }
}

fn assemble(dir: &std::path::Path, stage: Arc<Stage>) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(Agent(stage)));
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.sessions.set_ipc_port(27699);
    core
}

async fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(tokio::time::Instant::now() < deadline, "turn marks did not settle");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn entries(core: &EngineCore) -> Vec<SessionMessageEntry> {
    core.doc_host.open(CHAT).unwrap().doc().read_entries().unwrap()
}

fn marks(core: &EngineCore) -> Vec<(String, TurnMark)> {
    entries(core).into_iter().filter_map(|entry| entry.turn.map(|mark| (entry.id, mark))).collect()
}

fn mark(opener: &str, outcome: TurnOutcome) -> TurnMark {
    TurnMark { opened_by: opener.into(), outcome }
}

fn reply_id(core: &EngineCore, text: &str) -> String {
    entries(core).iter().find(|entry| {
        entry.role == MessageRole::Assistant && entry.parts.iter().any(|part| {
            matches!(part, MessagePart::Text { text: value, .. } if value == text)
        })
    }).unwrap().id.clone()
}

async fn begin() -> (tempfile::TempDir, EngineCore, Arc<Stage>) {
    let dir = tempfile::tempdir().unwrap();
    let stage = Arc::new(Stage::default());
    let core = assemble(dir.path(), stage.clone());
    core.sessions
        .dispatch(CHAT, HarnessId::Mock, request(), Some("u1".into()))
        .await.unwrap();
    wait_for(|| stage.events.lock().unwrap().is_some()).await;
    stage.send(started());
    (dir, core, stage)
}

#[tokio::test]
async fn a_normal_turn_is_marked_on_its_reply() {
    let (_dir, core, stage) = begin().await;
    assert_eq!(core.sessions.running_turn(CHAT).as_deref(), Some("u1"));
    stage.send(text("answer"));
    // A nonfatal error part is not the turn's outcome.
    stage.send(AgentEvent::Error { message: "nonfatal".into() });
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).is_none()).await;
    assert_eq!(marks(&core), vec![(reply_id(&core, "answer"), mark("u1", TurnOutcome::Completed))]);
    core.shutdown().await;
}

#[tokio::test]
async fn an_errored_turn_is_marked_on_its_reply() {
    let (_dir, core, stage) = begin().await;
    stage.send(text("partial"));
    stage.send(done(DoneStatus::Errored));
    wait_for(|| marks(&core).len() == 1).await;
    assert_eq!(marks(&core), vec![(reply_id(&core, "partial"), mark("u1", TurnOutcome::Errored))]);
    core.shutdown().await;
}

#[tokio::test]
async fn a_stop_before_output_marks_the_user_message() {
    let (_dir, core, _stage) = begin().await;
    core.sessions.interrupt(CHAT).await.unwrap();
    wait_for(|| marks(&core).len() == 1).await;
    assert_eq!(marks(&core), vec![("u1".into(), mark("u1", TurnOutcome::Interrupted))]);
    core.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_failed_retry_dispatch_marks_the_turn_errored() {
    let (_dir, core, failed) = transient_start();
    core.sessions
        .dispatch(CHAT, HarnessId::Mock, request(), Some("u1".into()))
        .await.unwrap();
    failed.notified().await;
    let descriptor = core.registry.descriptors().into_iter()
        .find(|descriptor| descriptor.id == HarnessId::Mock).unwrap();
    // Lose the harness before redispatch, rather than fail another spawned run.
    core.registry.register_lazy(
        descriptor,
        Box::new(|| true),
        Box::new(|| Err(HarnessError::NotInstalled("retry harness unavailable".into()))),
    );
    wait_for(|| core.sessions.session_status(CHAT).is_some_and(|session| {
        session.status == SessionStatus::Errored
    })).await;
    assert_eq!(marks(&core), vec![("u1".into(), mark("u1", TurnOutcome::Errored))]);
    core.shutdown().await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_spawn_retry_marks_the_turn_interrupted() {
    let (_dir, core, failed) = transient_start();
    core.sessions
        .dispatch(CHAT, HarnessId::Mock, request(), Some("u1".into()))
        .await.unwrap();
    failed.notified().await;
    assert_eq!(core.sessions.running_turn(CHAT).as_deref(), Some("u1"));
    assert!(core.sessions.interrupt(CHAT).await.unwrap());
    assert_eq!(marks(&core), vec![("u1".into(), mark("u1", TurnOutcome::Interrupted))]);
    assert!(!core.sessions.has_run(CHAT));
    core.shutdown().await;
}

#[tokio::test]
async fn an_empty_completed_turn_marks_the_user_message_once() {
    let (_dir, core, stage) = begin().await;
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).is_none()).await;
    stage.send(done(DoneStatus::Completed));
    core.shutdown().await;
    assert_eq!(marks(&core), vec![("u1".into(), mark("u1", TurnOutcome::Completed))]);
}

async fn queue_steer(core: &EngineCore, stage: &Stage) {
    core.sessions
        .dispatch(CHAT, HarnessId::Mock, request(), Some("u2".into()))
        .await.unwrap();
    wait_for(|| stage.steers.lock().unwrap().iter().any(|id| id == "u2")).await;
}

#[tokio::test]
async fn a_steer_inside_a_turn_does_not_settle_the_first_segment() {
    let (_dir, core, stage) = begin().await;
    stage.send(text("first"));
    queue_steer(&core, &stage).await;
    stage.send(steered());
    stage.send(text("second"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).is_none()).await;
    let first = reply_id(&core, "first");
    assert!(entries(&core).iter().find(|entry| entry.id == first).unwrap().turn.is_none());
    assert_eq!(marks(&core), vec![("a2".into(), mark("u1", TurnOutcome::Completed))]);
    let entries = entries(&core);
    assert_eq!(zeron_doc::turns(&entries, None), vec![zeron_doc::Turn {
        opened_by: Some("u1".into()),
        outcome: Some(TurnOutcome::Completed),
        start: entries.iter().position(|entry| entry.id == "u1").unwrap(),
        end: entries.iter().position(|entry| entry.id == "a2").unwrap(),
        last_id: "a2".into(),
    }]);
    core.shutdown().await;
}

#[tokio::test]
async fn a_steer_confirmed_after_done_opens_a_new_turn() {
    let (_dir, core, stage) = begin().await;
    stage.send(text("first"));
    queue_steer(&core, &stage).await;
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).is_none()).await;
    let first = reply_id(&core, "first");
    assert_eq!(marks(&core), vec![(first.clone(), mark("u1", TurnOutcome::Completed))]);
    stage.send(steered());
    wait_for(|| core.sessions.running_turn(CHAT).as_deref() == Some("u2")).await;
    stage.send(text("second"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 2).await;
    assert_eq!(marks(&core), vec![
        (first, mark("u1", TurnOutcome::Completed)),
        ("a2".into(), mark("u2", TurnOutcome::Completed)),
    ]);
    core.shutdown().await;
}

#[tokio::test]
async fn a_crashed_turn_and_its_recovery_have_separate_marks() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("device-id"), DEVICE).unwrap();
    let root = dir.path().join("orgs/dev-org/dev-user");
    let store = DocsStore::open(&root).unwrap();
    let doc = SessionDoc::init(CHAT).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    for (id, role, status, value) in [
        ("u1", MessageRole::User, MessageStatus::Complete, "work"),
        ("before-crash", MessageRole::Assistant, MessageStatus::Streaming, "partial"),
    ] {
        doc.push_message(&SessionMessageEntry {
            id: id.into(),
            role,
            status: Some(status),
            parts: vec![MessagePart::Text { id: "t0".into(), text: value.into() }],
            created_at: now,
            device_id: DEVICE.into(),
            continuation_of: None,
            duration_ms: None,
            turn: None,
            context_omitted: None,
        }).unwrap();
    }
    store.save_snapshot(CHAT, &doc.export_snapshot().unwrap()).unwrap();
    let journal = RunJournal::open(root.join("journals")).unwrap();
    journal.append(CHAT, &started()).unwrap();
    journal.append(CHAT, &text("partial")).unwrap();
    drop(journal);
    drop(store);
    let stage = Arc::new(Stage::default());
    let core = assemble(dir.path(), stage.clone());
    wait_for(|| stage.events.lock().unwrap().is_some()).await;
    assert_eq!(marks(&core), vec![("before-crash".into(), mark("u1", TurnOutcome::Interrupted))]);
    stage.send(started());
    stage.send(text("recovered"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 2).await;
    assert_eq!(marks(&core), vec![
        ("before-crash".into(), mark("u1", TurnOutcome::Interrupted)),
        (reply_id(&core, "recovered"), mark("u1", TurnOutcome::Completed)),
    ]);
    core.shutdown().await;
}

#[tokio::test]
async fn every_turn_opener_is_durable_only_until_it_is_marked() {
    let (dir, core, stage) = begin().await;
    let journal = RunJournal::open(dir.path().join("orgs/dev-org/dev-user/journals")).unwrap();
    assert_eq!(journal.turn_opener(CHAT).as_deref(), Some("u1"));
    stage.send(text("first answer"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && journal.turn_opener(CHAT).is_none()).await;
    core.sessions.steer(CHAT, "next", Some("u2".into())).await.unwrap();
    stage.send(steered());
    wait_for(|| core.sessions.running_turn(CHAT).as_deref() == Some("u2")).await;
    assert_eq!(journal.turn_opener(CHAT).as_deref(), Some("u2"));
    stage.send(text("second answer"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 2 && journal.turn_opener(CHAT).is_none()).await;
    core.shutdown().await;
}

#[tokio::test]
async fn a_continued_turn_keeps_its_original_opener_until_it_is_marked() {
    let (dir, core, stage) = begin().await;
    let journal = RunJournal::open(dir.path().join("orgs/dev-org/dev-user/journals")).unwrap();
    stage.send(text("first answer"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && journal.turn_opener(CHAT).is_none()).await;
    stage.send(steered());
    wait_for(|| core.sessions.running_turn(CHAT).as_deref() == Some("u1")).await;
    assert_eq!(journal.turn_opener(CHAT).as_deref(), Some("u1"));
    stage.send(text("continued answer"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 2 && journal.turn_opener(CHAT).is_none()).await;
    assert_eq!(marks(&core)[1], ("a2".into(), mark("u1", TurnOutcome::Completed)));
    core.shutdown().await;
}

#[tokio::test]
async fn a_crashed_first_turn_keeps_its_steered_segments_inside_the_turn() {
    for durable in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("device-id"), DEVICE).unwrap();
        let root = dir.path().join("orgs/dev-org/dev-user");
        let store = DocsStore::open(&root).unwrap();
        let doc = SessionDoc::init(CHAT).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        for (id, role, status) in [
            ("u1", MessageRole::User, MessageStatus::Complete),
            ("a1", MessageRole::Assistant, MessageStatus::Complete),
            ("u2", MessageRole::User, MessageStatus::Complete),
            ("a2", MessageRole::Assistant, MessageStatus::Streaming),
        ] {
            doc.push_message(&SessionMessageEntry {
                id: id.into(), role, status: Some(status),
                parts: vec![MessagePart::Text { id: "t0".into(), text: id.into() }],
                created_at: now, device_id: DEVICE.into(), continuation_of: None,
                duration_ms: None, turn: None, context_omitted: None,
            }).unwrap();
        }
        store.save_snapshot(CHAT, &doc.export_snapshot().unwrap()).unwrap();
        let journal = RunJournal::open(root.join("journals")).unwrap();
        journal.append(CHAT, &started()).unwrap();
        journal.append(CHAT, &text("partial")).unwrap();
        journal.append(CHAT, &steered()).unwrap();
        if durable {
            journal.note_turn_opener(CHAT, "u1");
        }
        drop(journal);
        drop(store);
        let stage = Arc::new(Stage::default());
        let core = assemble(dir.path(), stage.clone());
        let journal = RunJournal::open(root.join("journals")).unwrap();
        wait_for(|| !marks(&core).is_empty() && journal.turn_opener(CHAT).is_none()).await;
        assert_eq!(marks(&core), vec![("a2".into(), mark(if durable { "u1" } else { "u2" }, TurnOutcome::Interrupted))]);
        let turns = zeron_doc::turns(&entries(&core), None);
        assert_eq!(turns.iter().any(|turn| turn.outcome == Some(TurnOutcome::Completed)), !durable);
        let watch = core.doc_host.open(CHAT).unwrap().watch_messages();
        let published = watch.borrow().entries.clone();
        assert_eq!(published.iter().find(|entry| entry.id == "a1").unwrap().turn.is_some(), !durable);
        assert_eq!(journal.turn_opener(CHAT), None);
        core.shutdown().await;
    }
}

#[tokio::test]
async fn a_crashed_turn_keeps_an_opener_written_before_the_previous_reply() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("device-id"), DEVICE).unwrap();
    let root = dir.path().join("orgs/dev-org/dev-user");
    let store = DocsStore::open(&root).unwrap();
    let doc = SessionDoc::init(CHAT).unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    for (id, role, status) in [
        ("u1", MessageRole::User, MessageStatus::Complete),
        ("u2", MessageRole::User, MessageStatus::Complete),
        ("a1", MessageRole::Assistant, MessageStatus::Complete),
        ("a2", MessageRole::Assistant, MessageStatus::Streaming),
    ] {
        doc.push_message(&SessionMessageEntry {
            id: id.into(), role, status: Some(status),
            parts: vec![MessagePart::Text { id: "t0".into(), text: id.into() }],
            created_at: now, device_id: DEVICE.into(), continuation_of: None,
            duration_ms: None, turn: None, context_omitted: None,
        }).unwrap();
    }
    doc.set_turn_mark("a1", &mark("u1", TurnOutcome::Completed)).unwrap();
    store.save_snapshot(CHAT, &doc.export_snapshot().unwrap()).unwrap();
    let journal = RunJournal::open(root.join("journals")).unwrap();
    journal.append(CHAT, &started()).unwrap();
    journal.append(CHAT, &text("partial")).unwrap();
    journal.note_turn_opener(CHAT, "u2");
    drop(journal);
    drop(store);
    let core = assemble(dir.path(), Arc::new(Stage::default()));
    wait_for(|| marks(&core).len() == 2).await;
    assert_eq!(marks(&core), vec![
        ("a1".into(), mark("u1", TurnOutcome::Completed)),
        ("a2".into(), mark("u2", TurnOutcome::Interrupted)),
    ]);
    let turns = zeron_doc::turns(&entries(&core), None);
    assert_eq!(turns.iter().find(|turn| turn.last_id == "a2").unwrap().opened_by.as_deref(), Some("u2"));
    core.shutdown().await;
}
