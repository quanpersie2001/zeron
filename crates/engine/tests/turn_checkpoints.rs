use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;
use zeron_doc::{MessagePart, MessageRole, SessionMessageEntry, TurnOutcome};
use zeron_engine::{EngineCore, HarnessRegistry, RunJournal};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SteeringMode,
};

const CHAT: &str = "turn-checkpoints";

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
        "Turn checkpoints"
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
        cwd: "/provider-work".into(),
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
        assert!(tokio::time::Instant::now() < deadline, "turn checkpoints did not settle");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn entries(core: &EngineCore) -> Vec<SessionMessageEntry> {
    core.doc_host.open(CHAT).unwrap().doc().read_entries().unwrap()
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

fn journal(dir: &tempfile::TempDir) -> RunJournal {
    RunJournal::open(dir.path().join("orgs/dev-org/dev-user/journals")).unwrap()
}

fn marked(core: &EngineCore) -> Option<SessionMessageEntry> {
    entries(core).into_iter().find(|entry| entry.turn.is_some())
}

#[tokio::test]
async fn checkpoints_before_and_after_done_attach_to_the_marked_entry() {
    for after_done in [false, true] {
        let (dir, core, stage) = begin().await;
        let journal = journal(&dir);
        stage.send(text("answer"));
        let checkpoint = AgentEvent::Checkpoint { id: "provider-leaf".into() };
        if !after_done { stage.send(checkpoint.clone()); }
        stage.send(done(DoneStatus::Completed));
        wait_for(|| marked(&core).is_some() && core.sessions.running_turn(CHAT).is_none()).await;
        if after_done { stage.send(checkpoint); }
        let entry = marked(&core).unwrap();
        wait_for(|| journal.checkpoint(CHAT, &entry.id).unwrap().is_some()).await;
        let saved = journal.checkpoint(CHAT, &entry.id).unwrap().unwrap();
        assert_eq!(entry.turn.unwrap().outcome, TurnOutcome::Completed);
        assert_eq!(entry.role, MessageRole::Assistant);
        assert_eq!(saved.harness, HarnessId::Mock);
        assert_eq!(saved.session_id, "provider");
        assert_eq!(saved.cwd, "/provider-work");
        assert_eq!(saved.checkpoint, "provider-leaf");
        core.shutdown().await;
        assert!(!journal.replay(CHAT, 0).unwrap().iter().any(|(_, event)| matches!(event, AgentEvent::Checkpoint { .. })));
    }
}

#[tokio::test]
async fn errors_and_interruptions_never_save_checkpoints() {
    for outcome in [DoneStatus::Errored, DoneStatus::Interrupted] {
        let (dir, core, stage) = begin().await;
        stage.send(text("partial"));
        stage.send(AgentEvent::Checkpoint { id: "not-completed".into() });
        stage.send(done(outcome));
        wait_for(|| marked(&core).is_some()).await;
        core.shutdown().await;
        assert_eq!(journal(&dir).checkpoint(CHAT, &marked(&core).unwrap().id).unwrap(), None);
        assert!(!dir.path().join("orgs/dev-org/dev-user/journals").join(format!("{CHAT}.checkpoints")).exists());
    }
}

#[tokio::test]
async fn a_steered_turn_checkpoints_only_its_final_segment() {
    let (dir, core, stage) = begin().await;
    stage.send(text("first"));
    core.sessions.dispatch(CHAT, HarnessId::Mock, request(), Some("u2".into())).await.unwrap();
    wait_for(|| stage.steers.lock().unwrap().iter().any(|id| id == "u2")).await;
    stage.send(steered());
    stage.send(text("second"));
    stage.send(AgentEvent::Checkpoint { id: "last-leaf".into() });
    stage.send(done(DoneStatus::Completed));
    let journal = journal(&dir);
    wait_for(|| journal.checkpoint(CHAT, "a2").unwrap().is_some()).await;
    let entries = entries(&core);
    let first = entries.iter().find(|entry| entry.parts.iter().any(|part| matches!(part, MessagePart::Text { text, .. } if text == "first"))).unwrap();
    assert!(first.turn.is_none());
    assert_eq!(journal.checkpoint(CHAT, &first.id).unwrap(), None);
    assert_eq!(marked(&core).unwrap().id, "a2");
    core.shutdown().await;
}

#[tokio::test]
async fn a_harness_without_checkpoints_creates_no_sidecar() {
    let (dir, core, stage) = begin().await;
    stage.send(text("answer"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marked(&core).is_some()).await;
    core.shutdown().await;
    assert!(!dir.path().join("orgs/dev-org/dev-user/journals").join(format!("{CHAT}.checkpoints")).exists());
}

#[tokio::test]
async fn a_checkpoint_without_a_provider_session_is_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let stage = Arc::new(Stage::default());
    let core = assemble(dir.path(), stage.clone());
    core.sessions.dispatch(CHAT, HarnessId::Mock, request(), Some("u1".into())).await.unwrap();
    wait_for(|| stage.events.lock().unwrap().is_some()).await;
    stage.send(text("answer"));
    stage.send(AgentEvent::Checkpoint { id: "leaf".into() });
    stage.send(AgentEvent::Done { status: DoneStatus::Completed, result: None, error: None, session_id: None });
    wait_for(|| marked(&core).is_some()).await;
    core.shutdown().await;
    assert_eq!(journal(&dir).checkpoint(CHAT, &marked(&core).unwrap().id).unwrap(), None);
}
