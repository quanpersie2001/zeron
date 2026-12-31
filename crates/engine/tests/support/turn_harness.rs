use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use tokio::sync::mpsc;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SteeringMode,
};

#[derive(Default)]
pub struct Stage {
    pub events: Mutex<Option<mpsc::UnboundedSender<Result<AgentEvent, HarnessError>>>>,
    pub steers: Mutex<Vec<String>>,
}

impl Stage {
    pub fn send(&self, event: AgentEvent) {
        self.events
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .send(Ok(event))
            .unwrap();
    }
}

struct Agent {
    stage: Arc<Stage>,
    stops_turn_in_place: bool,
}

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Turn test"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn stops_turn_in_place(&self) -> bool {
        self.stops_turn_in_place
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
        *self.stage.events.lock().unwrap() = Some(tx.clone());
        let stage = self.stage.clone();
        let stops_turn_in_place = self.stops_turn_in_place;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => {
                        let _ = tx.send(Ok(done(DoneStatus::Interrupted)));
                        return;
                    }
                    _ = controls.turn.stop_requested(), if stops_turn_in_place => {
                        let _ = tx.send(Ok(done(DoneStatus::Interrupted)));
                    }
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        stage.steers.lock().unwrap().push(steer.message_id.unwrap());
                    }
                }
            }
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        })
        .boxed())
    }
}

pub fn request() -> RunRequest {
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

pub fn done(status: DoneStatus) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error: None,
        session_id: Some("provider".into()),
    }
}

pub fn started(cwd: &str) -> AgentEvent {
    AgentEvent::SessionStarted {
        harness: HarnessId::Mock,
        model: "mock".into(),
        tools: Vec::new(),
        cwd: cwd.into(),
        session_id: "provider".into(),
        assistant_message_id: "provider-a".into(),
    }
}

pub fn steered() -> AgentEvent {
    AgentEvent::Steered {
        assistant_message_id: None,
        next_assistant_message_id: Some("a2".into()),
    }
}

pub fn text(text: &str) -> AgentEvent {
    AgentEvent::TextDelta { text: text.into() }
}

pub fn assemble(dir: &std::path::Path, stage: Arc<Stage>, stops_turn_in_place: bool) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(Agent {
        stage,
        stops_turn_in_place,
    }));
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.sessions.set_ipc_port(27699);
    core
}

pub async fn wait_for(mut predicate: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "turn test did not settle"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
