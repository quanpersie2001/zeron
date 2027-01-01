use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use zeron_doc::{MessagePart, MessageRole, SessionCommandPayload, SessionMessageEntry};
use zeron_engine::delegation::Timing;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::delegation::wake_notice;
use zeron_proto::{
    AccessMode, AgentEvent, ChatConfig, ChildKind, DelegatedStatus, DelegatedTaskView, DeliveryState, DoneStatus,
    HarnessId, Model, NativeTurnOutcome, ReasoningLevel, RunRequest, SandboxLevel, Session, SessionStatus,
    SteeringMode, UserInputAnswer, UserInputQuestion, WaitingKind, WakeKind, WakeNotice,
};
use zeron_rpc::methods;

#[derive(Default)]
struct Stage {
    gates: Mutex<HashMap<String, watch::Sender<bool>>>,
    prompts: Mutex<Vec<String>>,
    cwds: Mutex<Vec<(String, String)>>,
}

impl Stage {
    fn gate(&self, name: &str) -> watch::Receiver<bool> {
        self.gates
            .lock()
            .unwrap()
            .entry(name.to_owned())
            .or_insert_with(|| watch::channel(false).0)
            .subscribe()
    }

    fn open(&self, name: &str) {
        drop(self.gate(name));
        self.gates.lock().unwrap()[name].send_replace(true);
    }
}

struct Scripted {
    id: HarnessId,
    persistent: bool,
    stage: Arc<Stage>,
}

fn done(status: DoneStatus, error: Option<String>) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error,
        session_id: Some("provider-session".into()),
    }
}

fn message_body(prompt: &str) -> &str {
    zeron_proto::agent_messages::agent_message_sender(prompt).map_or(prompt, |(_, body)| body)
}

async fn play(
    stage: &Stage,
    prompt: &str,
    tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>,
    controls: &mut RunControls,
) -> bool {
    let prompt = message_body(prompt);
    stage.prompts.lock().unwrap().push(prompt.to_owned());
    let mut reply = format!("ok {}", prompt.chars().take(12).collect::<String>());
    if let Some(name) = prompt.strip_prefix("hold ") {
        let mut gate = stage.gate(name);
        tokio::select! {
            () = async { drop(gate.wait_for(|open| *open).await) } => {}
            _ = controls.interrupt.cancelled() => {
                let _ = tx.send(Ok(done(DoneStatus::Interrupted, None))).await;
                return false;
            }
        }
        reply = format!("result {name}");
    }
    if prompt.starts_with("ask") || prompt.starts_with("approve") {
        let question = UserInputQuestion {
            id: "q1".into(),
            header: if prompt.starts_with("approve") { "Approve command".into() } else { "Branch".into() },
            question: "Which branch?".into(),
            options: if prompt.starts_with("approve") {
                vec!["Yes".into(), "No".into()]
            } else {
                vec!["main".into(), "next".into()]
            },
            multi_select: false,
            prefill: None,
            multiline: false,
            note: None,
        };
        let answers = (controls.request_input)(vec![question]).await.unwrap_or_default();
        reply = format!(
            "answered {}",
            answers.first().and_then(|a| a.labels.first()).cloned().unwrap_or_default()
        );
    }
    if prompt.starts_with("fail") {
        let _ = tx.send(Ok(done(DoneStatus::Errored, Some("boom".into())))).await;
        return false;
    }
    let _ = tx.send(Ok(AgentEvent::TextDelta { text: reply })).await;
    let _ = tx.send(Ok(done(DoneStatus::Completed, None))).await;
    true
}

#[async_trait]
impl Harness for Scripted {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        "Scripted"
    }
    fn supports_steering(&self) -> bool {
        self.persistent
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.stage.cwds.lock().unwrap().push((message_body(&request.prompt).to_owned(), request.cwd.clone()));
        let (tx, rx) = mpsc::channel(16);
        let (stage, persistent) = (self.stage.clone(), self.persistent);
        tokio::spawn(async move {
            if !play(&stage, &request.prompt, &tx, &mut controls).await || !persistent {
                return;
            }
            loop {
                tokio::select! {
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        let _ = tx
                            .send(Ok(AgentEvent::Steered { assistant_message_id: None, next_assistant_message_id: None }))
                            .await;
                        if !play(&stage, &steer.prompt, &tx, &mut controls).await {
                            return;
                        }
                    }
                    _ = controls.interrupt.cancelled() => {
                        let _ = tx.send(Ok(done(DoneStatus::Interrupted, None))).await;
                        return;
                    }
                }
            }
        });
        Ok(tokio_stream(rx))
    }
}

fn tokio_stream(
    rx: mpsc::Receiver<Result<AgentEvent, HarnessError>>,
) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
    futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) }).boxed()
}

fn fast() -> Timing {
    Timing {
        coalesce: Duration::from_millis(150),
        question_grace: Duration::from_millis(100),
        tick: Duration::from_millis(100),
        reply_local: Duration::from_secs(2),
        reply_remote: Duration::from_millis(300),
    }
}

struct Rig {
    core: EngineCore,
    stage: Arc<Stage>,
    seen: Arc<Mutex<Vec<Session>>>,
}

fn assemble(dir: &Path, stage: &Arc<Stage>, parent_persistent: bool) -> EngineCore {
    let registry = HarnessRegistry::new();
    for (id, persistent) in [
        (HarnessId::Mock, parent_persistent),
        (HarnessId::Codex, true),
        (HarnessId::Opencode, false),
    ] {
        registry.register(Arc::new(Scripted {
            id,
            persistent,
            stage: stage.clone(),
        }));
    }
    let core = EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.sessions.delegations().set_timing(fast());
    core.sessions.set_no_ipc_port();
    core
}

fn config(harness: HarnessId) -> ChatConfig {
    ChatConfig {
        harness,
        model: None,
        reasoning: None,
        unrecognized_reasoning: None,
        unrecognized_sandbox: None,
        model_options: Default::default(),
        sandbox: SandboxLevel::WorkspaceWrite,
        access: AccessMode::FullAccess,
        plan: false,
    }
}

fn run_request(harness: HarnessId, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        harness: Some(harness),
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: std::env::temp_dir().display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: AccessMode::FullAccess,
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        resume: None,
        attachments: Vec::new(),
        worktree: None,
        mcp: None,
        env: Default::default(),
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

impl Rig {
    fn new(dir: &Path, parent_persistent: bool) -> Self {
        let stage = Arc::new(Stage::default());
        let core = assemble(dir, &stage, parent_persistent);
        core.workspace
            .create_space(
                "space-delegation",
                &core.device_id,
                &std::env::temp_dir().display().to_string(),
                None,
                false,
            )
            .unwrap();
        core.workspace
            .create_chat(
                "parent",
                None,
                Some(&core.device_id),
                Some(config(HarnessId::Mock)),
                Some(std::env::temp_dir().display().to_string()),
            )
            .unwrap();
        Self::watch(core, stage)
    }

    fn watch(core: EngineCore, stage: Arc<Stage>) -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut rows = core.sessions.watch_sessions();
        let log = seen.clone();
        tokio::spawn(async move {
            while rows.changed().await.is_ok() {
                if let Some(row) = rows.borrow_and_update().iter().find(|s| s.chat_id == "parent") {
                    log.lock().unwrap().push(row.clone());
                }
            }
        });
        Self { core, stage, seen }
    }

    fn child(&self, id: &str, harness: HarnessId, device: &str) {
        self.core
            .workspace
            .create_chat_hosted(
                id,
                (device == self.core.device_id).then_some("space-delegation"),
                Some(device),
                None,
                Some(config(harness)),
                Some(std::env::temp_dir().display().to_string()),
                Some("parent".into()),
                Some(ChildKind::Subagent),
            )
            .unwrap();
    }

    fn send(&self, chat: &str, harness: HarnessId, prompt: &str) -> String {
        let message_id = uuid::Uuid::new_v4().to_string();
        self.core
            .doc_host
            .queue_command(
                chat,
                SessionCommandPayload::Run {
                    request: run_request(harness, prompt),
                    message_id: message_id.clone(),
                },
            )
            .unwrap();
        message_id
    }

    async fn rpc(&self, method: &str, params: Value) -> Result<Value, String> {
        zeron_rpc::memory_client(self.core.rpc_service())
            .call(method, params)
            .await
            .map_err(|e| e.to_string())
    }

    async fn delegate(&self, child: &str, harness: HarnessId, prompt: &str, wake: &str) -> String {
        let message_id = uuid::Uuid::new_v4().to_string();
        let task = self
            .rpc(
                methods::REGISTER_DELEGATED_TASK,
                json!({ "chatId": "parent", "childChatId": child, "messageId": message_id, "title": child, "completionWake": wake }),
            )
            .await
            .unwrap();
        self.core
            .doc_host
            .queue_command(
                child,
                SessionCommandPayload::Run {
                    request: run_request(harness, prompt),
                    message_id,
                },
            )
            .unwrap();
        task["taskId"].as_str().unwrap().to_owned()
    }

    async fn tasks(&self) -> Vec<DelegatedTaskView> {
        serde_json::from_value(
            self.rpc(methods::LIST_DELEGATED_TASKS, json!({ "chatId": "parent" }))
                .await
                .unwrap(),
        )
        .unwrap()
    }

    fn row(&self) -> Session {
        self.core.sessions.session_status("parent").expect("the parent has a row")
    }

    fn status_of(&self, chat: &str) -> Option<SessionStatus> {
        self.core.sessions.session_status(chat).map(|s| s.status)
    }

    fn entries(&self, chat: &str) -> Vec<SessionMessageEntry> {
        self.core.doc_host.open(chat).unwrap().doc().read_entries().unwrap()
    }

    fn wakes(&self) -> Vec<(WakeNotice, String)> {
        self.wakes_at("parent")
    }

    fn wakes_at(&self, chat: &str) -> Vec<(WakeNotice, String)> {
        self.entries(chat)
            .iter()
            .filter(|e| e.role == MessageRole::User)
            .filter_map(|e| match &e.parts[0] {
                MessagePart::Text { text, .. } => wake_notice(text).map(|(n, body)| (n, body.to_owned())),
                _ => None,
            })
            .collect()
    }

    async fn parent_working(&self) {
        self.send("parent", HarnessId::Mock, "hold main");
        self.until("the parent works", |r| r.status_of("parent") == Some(SessionStatus::Working)).await;
    }

    async fn parent_parked(&self) {
        self.stage.open("main");
        self.until("the parent waits", |r| {
            let row = r.row();
            row.status == SessionStatus::Idle && row.waiting.is_some()
        })
        .await;
    }

    async fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "never: {what}\nparent: {:?}\ntasks: {:#?}",
                self.core.sessions.session_status("parent"),
                self.core.sessions.delegations().of_parent("parent"),
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn finished(&self) {
        self.until("the parent finishes", |r| {
            let Some(row) = r.core.sessions.session_status("parent") else {
                return false;
            };
            row.status == SessionStatus::Idle && row.waiting.is_none() && row.last_completed_turn.is_some()
        })
        .await;
    }

    fn never_completed(&self) {
        for row in self.seen.lock().unwrap().iter() {
            assert!(row.last_completed_turn.is_none(), "a completion flickered: {row:?}");
            assert!(row.last_turn_outcome.is_none(), "an outcome flickered: {row:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fan_out_parks_the_parent_and_one_wake_brings_every_result() {
    for persistent in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), persistent);
        rig.child("a", HarnessId::Codex, &rig.core.device_id);
        rig.child("b", HarnessId::Opencode, &rig.core.device_id);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
        rig.delegate("b", HarnessId::Opencode, "hold b", "always").await;
        rig.parent_parked().await;
        let row = rig.row();
        let on = &row.waiting.as_ref().unwrap().on;
        assert_eq!(on.len(), 2);
        assert!(on.iter().all(|w| w.kind == WaitingKind::SubagentChat));
        assert_eq!(on[0].child_chat_id.as_deref(), Some("a"));
        assert_eq!(on[0].device_id.as_deref(), Some(rig.core.device_id.as_str()));
        assert_eq!(on[0].harness, Some(HarnessId::Codex));
        rig.until("both run", |r| {
            r.core
                .sessions
                .delegations()
                .of_parent("parent")
                .iter()
                .all(|t| t.status == DelegatedStatus::Running)
        })
        .await;

        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(rig.row().waiting.is_some());
        rig.never_completed();
        assert!(rig.wakes().is_empty());

        rig.stage.open("a");
        rig.stage.open("b");
        rig.finished().await;
        let wakes = rig.wakes();
        assert_eq!(wakes.len(), 1, "persistent {persistent}: one wake for both");
        let (notice, body) = &wakes[0];
        assert_eq!(notice.kind, WakeKind::Results);
        assert_eq!(notice.tasks.len(), 2);
        assert_eq!(notice.open, 0);
        assert!(notice.tasks.iter().all(|t| t.status == DelegatedStatus::Completed));
        assert!(body.contains("result a") && body.contains("result b"), "{body}");
        assert!(rig.tasks().await.iter().all(|t| t.task.delivery_state == DeliveryState::Acknowledged));
        let seen = rig.seen.lock().unwrap().clone();
        let woke = seen.iter().rposition(|r| r.status == SessionStatus::Working).unwrap();
        for row in &seen[..woke] {
            assert!(row.last_completed_turn.is_none(), "{row:?}");
        }
        assert!(
            rig.core.workspace.chat("parent").unwrap().unwrap().last_message_preview.is_none_or(|p| !p.contains("delegated")),
            "a wake is no preview"
        );
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_result_wakes_the_parent_and_only_the_last_one_finishes_it() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("b", HarnessId::Opencode, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "fail now", "always").await;
    rig.delegate("b", HarnessId::Opencode, "hold b", "always").await;
    rig.parent_parked().await;
    rig.until("the failure is told", |r| r.wakes().len() == 1).await;
    let (notice, body) = rig.wakes().remove(0);
    assert_eq!(notice.tasks[0].status, DelegatedStatus::Failed);
    assert_eq!(notice.open, 1);
    assert!(body.contains("Still running: b"), "{body}");
    rig.until("it waits again", |r| {
        let row = r.row();
        row.status == SessionStatus::Idle && row.waiting.as_ref().is_some_and(|w| w.on.len() == 1)
    })
    .await;
    rig.never_completed();
    rig.send("parent", HarnessId::Mock, "how is it going");
    rig.until("their message is answered", |r| {
        r.stage.prompts.lock().unwrap().iter().any(|p| p == "how is it going")
            && r.status_of("parent") == Some(SessionStatus::Idle)
    })
    .await;
    assert!(rig.row().waiting.is_some());
    rig.never_completed();
    rig.stage.open("b");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settled_only_waits_for_its_whole_cohort() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    for child in ["a", "b"] {
        rig.child(child, HarnessId::Opencode, &rig.core.device_id);
    }
    rig.parent_working().await;
    for child in ["a", "b"] {
        rig.delegate(child, HarnessId::Opencode, &format!("hold {child}"), "settledOnly").await;
    }
    rig.parent_parked().await;
    rig.stage.open("a");
    rig.until("a is in", |r| {
        r.row().waiting.as_ref().is_some_and(|w| w.on.len() == 1)
    })
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(rig.wakes().is_empty());
    rig.stage.open("b");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    assert_eq!(rig.wakes()[0].0.tasks.len(), 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_the_parent_stops_its_children_and_disposes_their_results() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    rig.core
        .doc_host
        .queue_command("parent", SessionCommandPayload::Interrupt {})
        .unwrap();
    rig.until("a is stopped", |r| r.status_of("a") == Some(SessionStatus::Idle)).await;
    let row = rig.row();
    assert!(row.waiting.is_none());
    assert_eq!(row.last_completed_turn, None);
    assert_eq!(row.last_turn_outcome.map(|o| o.status), Some(DoneStatus::Interrupted));
    let commands = rig.core.doc_host.open("far").unwrap().doc().read_commands().unwrap();
    assert!(commands.iter().any(|c| matches!(c.payload, SessionCommandPayload::Interrupt {})));
    rig.core.workspace.record_session(&remote_row("far", Some("turn-1"), SessionStatus::Idle));
    rig.stage.open("a");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(rig.wakes().is_empty());
    for task in rig.tasks().await {
        assert_eq!(task.task.status, DelegatedStatus::Cancelled);
        assert_eq!(task.task.delivery_state, DeliveryState::Disposed);
        assert_eq!(task.cohort, zeron_proto::CohortDisposition::Stopped);
    }
    rig.send("parent", HarnessId::Mock, "go on");
    rig.finished().await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archiving_the_parent_stops_its_children() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    rig.core.workspace.set_chat_archived("parent", true).unwrap();
    rig.until("a is stopped", |r| r.status_of("a") == Some(SessionStatus::Idle)).await;
    rig.until("nothing is waited on", |r| r.row().waiting.is_none()).await;
    assert!(rig.wakes().is_empty());
    rig.core.shutdown().await;
}

fn remote_row(chat: &str, completed: Option<&str>, status: SessionStatus) -> Session {
    let now = chrono::Utc::now();
    Session {
        last_turn_outcome: completed.map(|_| NativeTurnOutcome {
            status: DoneStatus::Completed,
            finished_at: now,
            resumes: false,
        }),
        terminal_activity: None,
        last_completed_turn: completed.map(str::to_owned),
        chat_id: chat.into(),
        device_id: "other-device".into(),
        status,
        started_at: None,
        updated_at: now,
        running_subagents: 0,
        background_tasks: Vec::new(),
        waiting: None,
        blocked_on_wait: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wait_on_another_device_survives_a_restart_and_a_quiet_spell() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), false);
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.core.workspace.record_session(&remote_row("far", None, SessionStatus::Working));
    rig.parent_parked().await;
    rig.until("it runs over there", |r| {
        r.core.sessions.delegations().of_parent("parent")[0].status == DelegatedStatus::Running
    })
    .await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);

    let rig = Rig::watch(assemble(dir.path(), &stage, false), stage);
    rig.until("it waits again after the restart", |r| {
        r.core
            .sessions
            .session_status("parent")
            .and_then(|s| s.waiting)
            .is_some_and(|w| w.on.len() == 1 && w.on[0].child_chat_id.as_deref() == Some("far"))
    })
    .await;
    let mut quiet = remote_row("far", None, SessionStatus::Working);
    quiet.updated_at -= chrono::Duration::hours(6);
    rig.core.workspace.record_session(&quiet);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let task = rig.tasks().await.remove(0);
    assert_eq!(task.task.status, DelegatedStatus::Running);
    assert!(task.unreachable, "said to be out of reach, not failed");
    assert!(rig.wakes().is_empty());

    rig.core.workspace.record_session(&remote_row("far", Some("turn-1"), SessionStatus::Idle));
    rig.finished().await;
    let (notice, body) = rig.wakes().remove(0);
    assert_eq!(notice.tasks[0].device_id, "other-device");
    assert_eq!(notice.tasks[0].status, DelegatedStatus::Completed);
    assert!(body.contains("read_chat"), "{body}");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_wake_lost_to_a_restart_is_sent_again() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), false);
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.parent_parked().await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);
    let store = find(dir.path(), "delegated-tasks.json");
    let mut state: Value = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    state["tasks"][0]["status"] = json!("completed");
    state["tasks"][0]["result"] = json!("the parser is fixed");
    state["tasks"][0]["deliveryState"] = json!("delivered");
    state["tasks"][0]["deliveryMessageId"] = json!("delegated-lost");
    std::fs::write(&store, serde_json::to_vec(&state).unwrap()).unwrap();

    let rig = Rig::watch(assemble(dir.path(), &stage, false), stage);
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    assert!(rig.wakes()[0].1.contains("the parser is fixed"));
    rig.core.shutdown().await;
}

fn find(dir: &Path, name: &str) -> std::path::PathBuf {
    let mut left = vec![dir.to_path_buf()];
    while let Some(at) = left.pop() {
        for entry in std::fs::read_dir(&at).unwrap().flatten() {
            if entry.path().is_dir() {
                left.push(entry.path());
            } else if entry.file_name() == name {
                return entry.path();
            }
        }
    }
    panic!("no {name}");
}

async fn answer(rig: &Rig, child: &str, label: &str) {
    let request_id = rig
        .entries(child)
        .iter()
        .flat_map(|e| e.parts.clone())
        .find_map(|p| match p {
            MessagePart::Input { request_id, resolved: false, .. } => Some(request_id),
            _ => None,
        })
        .unwrap();
    rig.core
        .doc_host
        .queue_command(
            child,
            SessionCommandPayload::RespondInput {
                request_id,
                answers: vec![UserInputAnswer {
                    question_id: "q1".into(),
                    labels: vec![label.into()],
                }],
            },
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_childs_question_wakes_the_parent() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Opencode, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Opencode, "ask", "always").await;
    rig.parent_parked().await;
    rig.until("the parent is asked", |r| r.wakes().len() == 1).await;
    let (notice, body) = rig.wakes().remove(0);
    assert_eq!(notice.kind, WakeKind::Question);
    assert_eq!(notice.tasks[0].chat_id, "a");
    assert!(body.contains("Which branch?") && body.contains("main | next") && body.contains("request="), "{body}");
    rig.until("it waits on", |r| {
        let row = r.row();
        row.status == SessionStatus::Idle && row.waiting.is_some()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.wakes().len(), 1);
    answer(&rig, "a", "next").await;
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 2);
    assert!(rig.wakes()[1].1.contains("answered next"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_answered_first_and_every_approval_stay_the_persons() {
    for (prompt, label, grace) in [
        ("ask", "main", Duration::from_secs(600)),
        ("approve", "Yes", Duration::from_millis(50)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let rig = Rig::new(dir.path(), true);
        rig.core.sessions.delegations().set_timing(Timing { question_grace: grace, ..fast() });
        rig.child("a", HarnessId::Opencode, &rig.core.device_id);
        rig.parent_working().await;
        rig.delegate("a", HarnessId::Opencode, prompt, "always").await;
        rig.parent_parked().await;
        rig.until("the child asks", |r| {
            r.core.sessions.delegations().of_parent("parent")[0].status == DelegatedStatus::AwaitingInput
        })
        .await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(rig.wakes().is_empty(), "{prompt}");
        answer(&rig, "a", label).await;
        rig.finished().await;
        let wakes = rig.wakes();
        assert_eq!(wakes.len(), 1, "{prompt}: the result alone");
        assert_eq!(wakes[0].0.kind, WakeKind::Results);
        assert!(rig.tasks().await[0].task.input.is_none());
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn acknowledged_and_cancelled_tasks_release_the_parent_without_a_wake() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), false);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.child("b", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    let a = rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    let b = rig.delegate("b", HarnessId::Codex, "hold b", "always").await;
    rig.until("b works", |r| r.status_of("b") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    let update = |task: &str, action: &str| {
        json!({ "chatId": "parent", "taskId": task, "action": action, "status": "completed" })
    };
    rig.rpc(methods::UPDATE_DELEGATED_TASK, update(&a, "acknowledge")).await.unwrap();
    rig.never_completed();
    let cancelled = rig.rpc(methods::UPDATE_DELEGATED_TASK, update(&b, "cancel")).await.unwrap();
    assert_eq!(cancelled["ok"], true);
    rig.until("b is stopped", |r| r.status_of("b") == Some(SessionStatus::Idle)).await;
    rig.finished().await;
    assert!(rig.wakes().is_empty());
    assert_eq!(rig.row().last_turn_outcome.map(|o| o.status), Some(DoneStatus::Completed));
    let other = rig
        .rpc(methods::UPDATE_DELEGATED_TASK, json!({ "chatId": "a", "taskId": b, "action": "cancel" }))
        .await
        .unwrap();
    assert_eq!(other["ok"], false);
    rig.rpc(
        methods::REGISTER_DELEGATED_TASK,
        json!({ "chatId": "a", "childChatId": "b", "messageId": "m" }),
    )
    .await
    .unwrap_err();
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_follow_up_is_a_task_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "first", "always").await;
    rig.parent_parked().await;
    rig.finished().await;
    let first_end = rig.row().last_completed_turn;
    rig.delegate("a", HarnessId::Codex, "hold second", "always").await;
    rig.until("it waits on the follow-up", |r| r.row().waiting.is_some()).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.wakes().len(), 1);
    rig.stage.open("second");
    rig.until("the follow-up's result finishes it", |r| {
        let row = r.row();
        row.waiting.is_none() && row.last_completed_turn != first_end
    })
    .await;
    assert_eq!(rig.wakes().len(), 2);
    assert!(rig.wakes()[1].1.contains("result second"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_child_the_engines_stop_cut_off_goes_on_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    assert!(rig.wakes().is_empty());
    drop(rig);

    let rig = Rig::watch(assemble(dir.path(), &stage, true), stage);
    rig.until("a is picked back up", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(rig.wakes().is_empty(), "{:?}", rig.wakes());
    rig.until("its parent waits on", |r| {
        r.core.sessions.session_status("parent").is_some_and(|s| s.waiting.is_some())
    })
    .await;
    rig.stage.open("a");
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    assert_eq!(rig.wakes()[0].0.tasks[0].status, DelegatedStatus::Completed);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_side_chat_is_never_a_task() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    for (id, kind) in [("side", Some(ChildKind::Side)), ("legacy", None)] {
        rig.core.workspace.create_chat_hosted(
            id, None, Some(&rig.core.device_id), None, Some(config(HarnessId::Codex)),
            Some(std::env::temp_dir().display().to_string()), Some("parent".into()), kind,
        ).unwrap();
        let error = rig.rpc(
            methods::REGISTER_DELEGATED_TASK,
            json!({"chatId":"parent", "childChatId":id, "messageId":"m"}),
        ).await.unwrap_err();
        assert!(error.contains("only a subagent child reports to this chat"), "{error}");
        assert!(rig.tasks().await.is_empty());
    }
    rig.send("parent", HarnessId::Mock, "main task");
    rig.finished().await;
    let parent_entries = rig.entries("parent");
    let parent_prompts = rig.stage.prompts.lock().unwrap().len();
    let completed = rig.row().last_completed_turn;
    for id in ["side", "legacy"] {
        rig.send(id, HarnessId::Codex, "independent answer");
        rig.until("the side chat finishes", |r| {
            r.core.sessions.session_status(id).is_some_and(|row| {
                row.status == SessionStatus::Idle && row.last_completed_turn.is_some()
            })
        }).await;
    }
    // Allow the same coalescing window that would deliver a delegated completion wake.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(rig.tasks().await.is_empty());
    assert!(rig.wakes().is_empty());
    assert_eq!(rig.entries("parent"), parent_entries);
    assert_eq!(rig.row().last_completed_turn, completed);
    assert_eq!(rig.stage.prompts.lock().unwrap().len(), parent_prompts + 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn audit_failed_worktree_leaves_parent_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let repo = work.path().join("unborn");
    std::fs::create_dir(&repo).unwrap();
    // A project just `git init`ed: on a branch, no commit yet.
    assert!(std::process::Command::new("git").args(["init", "-q", "-b", "main"]).current_dir(&repo).status().unwrap().success());
    let rig = Rig::new(dir.path(), true);
    rig.core.repos.set_worktree_settings(zeron_proto::WorktreeSettings {
        use_custom_directory: true,
        custom_directory: Some(work.path().join("worktrees").to_string_lossy().into_owned()),
    }).await.unwrap();
    rig.core.workspace.create_space("space-unborn", &rig.core.device_id, &repo.display().to_string(), None, true).unwrap();
    rig.core.workspace.create_chat_hosted("kid", Some("space-unborn"), Some(&rig.core.device_id), None,
        Some(config(HarnessId::Codex)), None, Some("parent".into()), Some(ChildKind::Subagent)).unwrap();
    rig.parent_working().await;
    let message_id = uuid::Uuid::new_v4().to_string();
    rig.rpc(methods::REGISTER_DELEGATED_TASK, json!({ "chatId": "parent", "childChatId": "kid", "messageId": message_id, "title": "kid", "completionWake": "always" })).await.unwrap();
    let mut request = run_request(HarnessId::Codex, "do it");
    request.cwd = repo.display().to_string();
    request.worktree = Some(zeron_proto::WorktreeSpec { repo_path: repo.display().to_string(), base: "main".into(), space_id: Some("space-unborn".into()) });
    rig.core.doc_host.queue_command("kid", SessionCommandPayload::Run { request, message_id }).unwrap();
    rig.parent_parked().await;
    rig.until("a rejected first run wakes its parent", |r| !r.wakes().is_empty()).await;
    let commands = rig.core.doc_host.open("kid").unwrap().doc().read_commands().unwrap();
    assert_eq!(commands[0].status, zeron_doc::SessionCommandStatus::Rejected);
    assert!(commands[0].resolution.as_deref().is_some_and(|reason| reason.contains("isolated checkout")));
    assert_eq!(rig.wakes()[0].0.tasks[0].status, DelegatedStatus::Failed);
    let mut follow_up = run_request(HarnessId::Codex, "try again");
    follow_up.cwd = repo.display().to_string();
    let retry = rig.core.doc_host.queue_command("kid", SessionCommandPayload::Run {
        request: follow_up, message_id: "follow-up".into(),
    }).unwrap();
    rig.until("the follow-up also refuses the shared checkout", |r| {
        r.core.doc_host.open("kid").unwrap().doc().read_commands().unwrap().iter()
            .any(|c| c.id == retry && c.status == zeron_doc::SessionCommandStatus::Rejected)
    }).await;
    assert!(rig.core.sessions.session_status("kid").is_none());
    rig.core.shutdown().await;
}


fn git(cwd: &Path, args: &[&str]) {
    let out = std::process::Command::new("git").current_dir(cwd)
        .args(["-c","user.name=T","-c","user.email=t@example.test"]).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?} {}", String::from_utf8_lossy(&out.stderr));
}

async fn isolated(dir: &Path, work: &Path, repo: &Path) -> Rig {
    let rig = Rig::new(dir, true);
    rig.core.repos.set_worktree_settings(zeron_proto::WorktreeSettings {
        use_custom_directory: true,
        custom_directory: Some(work.join("worktrees").to_string_lossy().into_owned()),
    }).await.unwrap();
    rig.core.workspace.create_space("iso", &rig.core.device_id, &repo.display().to_string(), None, true).unwrap();
    rig.core.workspace.create_chat_hosted("kid", Some("iso"), Some(&rig.core.device_id), None,
        Some(config(HarnessId::Codex)), None, Some("parent".into()), Some(ChildKind::Subagent)).unwrap();
    rig
}

fn iso_run(rig: &Rig, repo: &Path, prompt: &str, spec: bool) -> String {
    let mut request = run_request(HarnessId::Codex, prompt);
    request.cwd = repo.display().to_string();
    if spec {
        request.worktree = Some(zeron_proto::WorktreeSpec { repo_path: repo.display().to_string(), base: "main".into(), space_id: Some("iso".into()) });
    }
    rig.core.doc_host.queue_command("kid", SessionCommandPayload::Run { request, message_id: uuid::Uuid::new_v4().to_string() }).unwrap()
}

fn status(rig: &Rig, id: &str) -> zeron_doc::SessionCommandStatus {
    rig.core.doc_host.open("kid").unwrap().doc().read_commands().unwrap().into_iter().find(|c| c.id == id).unwrap().status
}

#[tokio::test(flavor = "multi_thread")]
async fn rev_steer_and_queue_after_failed_isolation() {
    for way in ["steer", "queue"] {
        let dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let repo = work.path().join("unborn");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        let rig = isolated(dir.path(), work.path(), &repo).await;
        let id = iso_run(&rig, &repo, "first", true);
        rig.until("rejected", |r| status(r, &id) == zeron_doc::SessionCommandStatus::Rejected).await;
        let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(rig.core.rpc_service(), "parent".into()));
        let sent = if way == "steer" {
            agent.call(methods::QUEUE_COMMAND, json!({"chatId":"kid","command":{"kind":"steer","prompt":"again","messageId":"again-1"}})).await
        } else {
            agent.call(methods::QUEUE_MESSAGE, json!({"chatId":"kid","text":"again"})).await
        };
        assert!(sent.is_ok());
        let end = tokio::time::Instant::now() + Duration::from_secs(6);
        while rig.stage.cwds.lock().unwrap().is_empty() && tokio::time::Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let ran = rig.stage.cwds.lock().unwrap().clone();
        assert!(ran.is_empty(), "{way} ran in shared checkout: {ran:?}");
        rig.core.shutdown().await;
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn rev_failing_post_checkout_hook_leaks_each_time() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let repo = work.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    let hook = repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\nexit 2\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let rig = isolated(dir.path(), work.path(), &repo).await;
    for n in 0..3 {
        let id = iso_run(&rig, &repo, "go", n == 0);
        rig.until("settled", |r| status(r, &id) != zeron_doc::SessionCommandStatus::Pending).await;
        let made = std::fs::read_dir(work.path().join("worktrees/repo")).map(|d| d.count()).unwrap_or(0);
        let c = rig.core.doc_host.open("kid").unwrap().doc().read_commands().unwrap().into_iter().find(|c| c.id == id).unwrap();
        assert_eq!(made, 1);
        assert_ne!(rig.core.workspace.chat("kid").unwrap().unwrap().cwd.as_deref(), repo.to_str());
        if n == 0 { assert_eq!(c.status, zeron_doc::SessionCommandStatus::Rejected); assert_eq!(c.resolution.as_deref(), Some("The isolated checkout was kept. Sending again will use it.")); } else { assert_eq!(c.status, zeron_doc::SessionCommandStatus::Applied); }
    }
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rev_crash_before_applied_settles_a_resuming_child() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("a", HarnessId::Codex, "hold a", "always").await;
    rig.until("a works", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);
    // The state on disk when the engine dies after the user message is written and before the command's outcome is.
    {
        let store = zeron_sync::DocsStore::open(dir.path().join("orgs/dev-org/dev-user")).unwrap();
        let raw = loro::LoroDoc::new();
        raw.import(&store.load_snapshot("a").unwrap().unwrap()).unwrap();
        let doc = zeron_doc::SessionDoc::from_doc(raw);
        let id = doc.read_commands().unwrap()[0].id.clone();
        doc.set_command_status(&id, zeron_doc::SessionCommandStatus::Pending, None).unwrap();
        store.save_snapshot("a", &doc.export_snapshot().unwrap()).unwrap();
    }
    let rig = Rig::watch(assemble(dir.path(), &stage, true), stage);
    rig.until("a is picked back up", |r| r.status_of("a") == Some(SessionStatus::Working)).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let t = rig.core.sessions.delegations().of_parent("parent");
    assert!(!t[0].status.is_settled());
    assert!(rig.wakes().is_empty());
    rig.core.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn rev_scratch_behind_a_symlinked_data_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("real/scratch")).unwrap();
    for (name, link) in [("real", false), ("link", true)] {
        let dir = root.join(name);
        if link { std::os::unix::fs::symlink(root.join("real"), &dir).unwrap(); }
        let stage = Arc::new(Stage::default());
        let core = assemble(&dir, &stage, true);
        let rpc = core.rpc_service();
        let person = zeron_rpc::memory_client(rpc.clone());
        let parent = format!("p-{name}");
        person.call(methods::MUTATE, json!({"op":"createChat","chatId":parent,"deviceId":core.device_id,
            "config":{"harness":"codex","sandbox":"workspace-write","access":"full-access"}})).await.unwrap();
        let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(rpc.clone(), parent.clone()));
        let made = agent.call(methods::MUTATE, json!({"op":"createChat","chatId":format!("k-{name}"),"deviceId":core.device_id,
            "parentChatId":parent,"childKind":"subagent","cwd":format!("~/.zeron/scratch/2026-12-31-{name}"),
            "config":{"harness":"codex","sandbox":"workspace-write","access":"supervised"}})).await;
        assert!(made.is_ok(), "{name}: {made:?}");
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn rev_bare_layout_claim() {
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let root = work.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main", "seed"]);
    git(&root.join("seed"), &["commit", "-q", "--allow-empty", "-m", "b"]);
    std::fs::create_dir(root.join("proj")).unwrap();
    git(&root, &["clone", "-q", "--bare", "seed", "proj/.bare"]);
    git(&root.join("proj/.bare"), &["worktree", "add", "-q", "../main", "main"]);
    let rig = Rig::new(dir.path(), true);
    rig.core.workspace.claim_chat("c", Some(root.join("proj/main").to_str().unwrap())).unwrap();
    let c = rig.core.workspace.chat("c").unwrap().unwrap();
    let s = rig.core.workspace.space(c.space_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(Path::new(&s.path), root.join("proj/main"));
    assert!(rig.core.workspace.create_space("bare-project", &rig.core.device_id,
        root.join("proj/.bare").to_str().unwrap(), None, true).is_err());
    assert!(rig.core.workspace.add_local_project(&root.join("proj/.bare"), None, None).is_err());
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unmarked_child_keeps_its_registered_checkout_on_any_branch() {
    let dir = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let repo = work.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    let rig = isolated(dir.path(), work.path(), &repo).await;
    let checkout = work.path().join("legacy");
    git(&repo, &["worktree", "add", "-b", "old-child", checkout.to_str().unwrap()]);
    rig.core.workspace.set_chat_cwd("kid", checkout.to_str().unwrap()).unwrap();
    std::fs::write(checkout.join("ongoing"), "work in progress").unwrap();
    for branch in ["old-child", "another-branch"] {
        if branch == "another-branch" { git(&checkout, &["checkout", "-b", branch]); }
        let id = iso_run(&rig, &repo, "go", true);
        rig.until("legacy child runs", |r| status(r, &id) == zeron_doc::SessionCommandStatus::Applied).await;
        assert_eq!(rig.core.workspace.chat("kid").unwrap().unwrap().cwd.as_deref(), checkout.to_str());
        assert!(checkout.join("ongoing").is_file());
    }
    assert!(rig.stage.cwds.lock().unwrap().iter().all(|(_, cwd)| Path::new(cwd) == checkout));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deletion_cleans_a_safe_child_checkout_but_archiving_keeps_it() {
    for case in ["clean", "shared", "remote", "parent", "home-relative", "alias", "elsewhere", "gone"] {
    let dir = tempfile::tempdir().unwrap();
    if case == "home-relative" && cfg!(windows) { continue; }
    let home = std::fs::canonicalize(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap()).unwrap();
    let work = tempfile::tempdir_in(&home).unwrap();
    let repo = work.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "base"]);
    let rig = isolated(dir.path(), work.path(), &repo).await;
    let id = iso_run(&rig, &repo, "go", true);
    rig.until("child ran", |r| status(r, &id) == zeron_doc::SessionCommandStatus::Applied).await;
    let cwd = rig.core.workspace.chat("kid").unwrap().unwrap().cwd.unwrap();
    rig.core.workspace.set_chat_archived("kid", true).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(Path::new(&cwd).is_dir());
    if !matches!(case, "clean" | "remote") {
        let other = match case {
            "parent" => work.path().to_string_lossy().into_owned(),
            "gone" => work.path().join("gone").to_string_lossy().into_owned(),
            "home-relative" => format!("~/{}", Path::new(&cwd).strip_prefix(&home).unwrap().display()),
            "alias" if cfg!(target_os = "macos") => format!("/System/Volumes/Data{cwd}"),
            _ => cwd.clone(),
        };
        let device = if case == "elsewhere" { "other-device" } else { &rig.core.device_id };
        rig.core.workspace.create_chat_hosted("other", None, Some(device), None,
            None, Some(other), None, None).unwrap();
    } else if case == "remote" {
        rig.core.workspace.set_chat_host("kid", "other-device").unwrap();
    }
    assert!(rig.core.workspace.delete_chat("kid").unwrap());
    if matches!(case, "clean" | "parent" | "elsewhere" | "gone") {
        rig.until("deleted child's clean checkout removed", |_| !Path::new(&cwd).exists()).await;
    } else {
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(Path::new(&cwd).exists(), "{case}");
    }
    rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_parent_does_not_grant_its_cwd_to_a_raw_local_run() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.core.workspace.set_chat_host("parent", "other-device").unwrap();
    rig.core.workspace.create_chat_hosted("kid", None, Some(&rig.core.device_id), None,
        Some(config(HarnessId::Codex)), Some(dir.path().to_string_lossy().into_owned()),
        Some("parent".into()), Some(ChildKind::Subagent)).unwrap();
    let id = rig.core.doc_host.queue_command("kid", SessionCommandPayload::Run {
        request: run_request(HarnessId::Codex, "go"), message_id: "raw".into(),
    }).unwrap();
    rig.until("raw run refused", |r| status(r, &id) == zeron_doc::SessionCommandStatus::Rejected).await;
    assert!(rig.stage.cwds.lock().unwrap().is_empty());
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_retry_never_shows_two_live_attempts_of_one_message() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("kid", HarnessId::Codex, "other-device");
    let handle = rig.core.doc_host.open_local("kid").unwrap();
    let old: zeron_doc::SessionCommandEntry = serde_json::from_value(json!({
        "id":"old", "payload":{"kind":"run", "messageId":"retry-task", "request":run_request(HarnessId::Codex, "go")},
        "issuedBy":rig.core.device_id, "issuedAt":1, "expiresAt":2, "status":"pending"
    })).unwrap();
    handle.doc().queue_command(&old).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let changes = seen.clone();
    let watched = handle.clone();
    let _subscription = handle.doc().doc().subscribe_root(Arc::new(move |_| {
        changes.lock().unwrap().push(watched.doc().read_commands().unwrap());
    }));
    rig.core.doc_host.retry_delivery("kid").unwrap();
    let snapshots = seen.lock().unwrap();
    assert!(!snapshots.is_empty());
    for commands in snapshots.iter() {
        assert!(commands.iter().filter(|command| command.status == zeron_doc::SessionCommandStatus::Pending).count() <= 1,
            "a peer could run the message twice: {commands:?}");
    }
    drop(snapshots);
    assert_eq!(handle.doc().read_commands().unwrap().len(), 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_only_failure_is_recovered_once_on_restart() {
    check_command_only_failure(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_only_failure_is_noticed_when_its_document_loads() {
    check_command_only_failure(false).await;
}

async fn check_command_only_failure(restart: bool) {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    rig.child("a", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.rpc(methods::REGISTER_DELEGATED_TASK, json!({
        "chatId":"parent", "childChatId":"a", "messageId":"first", "completionWake":"always",
    })).await.unwrap();
    rig.parent_parked().await;
    let stage = rig.stage.clone();
    let doc = zeron_doc::SessionDoc::from_doc(loro::LoroDoc::new());
    let command: zeron_doc::SessionCommandEntry = serde_json::from_value(json!({
        "id":"rejected", "payload":{"kind":"run", "messageId":"first", "request":run_request(HarnessId::Codex, "go")},
        "issuedBy":"other-device", "issuedAt":1, "status":"rejected", "resolution":"private diagnostic",
    })).unwrap();
    doc.queue_command(&command).unwrap();
    let rig = if restart {
        rig.core.shutdown().await;
        drop(rig);
        let store = zeron_sync::DocsStore::open(dir.path().join("orgs/dev-org/dev-user")).unwrap();
        store.save_snapshot("a", &doc.export_snapshot().unwrap()).unwrap();
        drop(store);
        Rig::watch(assemble(dir.path(), &stage, true), stage)
    } else {
        rig.core.doc_host.store().save_snapshot("a", &doc.export_snapshot().unwrap()).unwrap();
        rig.core.doc_host.open_local("a").unwrap();
        rig
    };
    rig.until("command-only rejection settles", |r| r.core.sessions.delegations().of_parent("parent")[0].status == DelegatedStatus::Failed).await;
    rig.until("command-only rejection wakes", |r| r.wakes().len() == 1).await;
    assert!(!rig.wakes()[0].1.contains("private diagnostic"));
    rig.core.shutdown().await;
}

impl Rig {
    fn destination(&self) -> zeron_mcp::Tools {
        self.core.workspace.create_chat(
            "new-parent", None, Some(&self.core.device_id), Some(config(HarnessId::Mock)),
            Some(std::env::temp_dir().display().to_string()),
        ).unwrap();
        self.core.workspace.rename_chat("parent", "Release prep").unwrap();
        self.tools("new-parent")
    }

    /// Agents read the published chat list, which follows a change a moment later.
    async fn listed_here(&self, child: &str) {
        self.until("the chat list shows the move", |r| {
            r.core.workspace.watch_chats().borrow().iter()
                .any(|c| c.id == child && c.parent_chat_id.as_deref() == Some("new-parent"))
        }).await;
    }

    fn tools(&self, chat: &str) -> zeron_mcp::Tools {
        zeron_mcp::Tools::new(Arc::new(zeron_mcp::Zeron::with_client(
            zeron_rpc::memory_client(zeron_rpc::agent_service(self.core.rpc_service(), chat.into())),
            zeron_mcp::Origin {
                chat_id: Some(chat.into()), delegation: zeron_mcp::Delegation::Parent, ..Default::default()
            },
        )))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn children_report_here() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    let tools = rig.destination();
    for id in ["running", "asking", "approval", "idle", "side", "branch", "archived"] {
        rig.child(id, HarnessId::Codex, &rig.core.device_id);
    }
    for (id, kind) in [("side", Some(ChildKind::Side)), ("branch", None)] {
        let mut row = rig.core.workspace.chat(id).unwrap().unwrap();
        row.child_kind = kind;
        rig.core.workspace.import_chat_row(&row).unwrap();
    }
    rig.core.workspace.set_chat_archived("archived", true).unwrap();
    rig.parent_working().await;
    rig.delegate("running", HarnessId::Codex, "hold running", "always").await;
    rig.delegate("asking", HarnessId::Codex, "ask", "always").await;
    rig.delegate("approval", HarnessId::Codex, "approve", "always").await;
    rig.until("children ask", |r| {
        ["asking", "approval"].iter().all(|id| {
            r.status_of(id) == Some(SessionStatus::AwaitingInput)
                && r.entries(id).iter().flat_map(|e| &e.parts).any(|p| matches!(p, MessagePart::Input { .. }))
        })
    }).await;
    let reply = tools.call("take_over_children", json!({"from":"Release prep"})).await.unwrap();
    assert_eq!(reply["from"], "parent");
    assert_eq!(reply["children"].as_array().unwrap().len(), 4);
    let approval = reply["children"].as_array().unwrap().iter().find(|c| c["id"] == "approval").unwrap();
    assert_eq!(approval["awaitingApproval"], true);
    assert!(approval["question"].is_null());
    let asking = reply["children"].as_array().unwrap().iter().find(|c| c["id"] == "asking").unwrap();
    let question = &asking["question"];
    assert_eq!(question["questions"][0]["question"], "Which branch?");
    assert_eq!(question["questions"][0]["options"], json!(["main", "next"]));
    rig.listed_here("asking").await;
    rig.listed_here("idle").await;
    tools.call("respond_to_input", json!({
        "chat":"asking", "request_id":question["requestId"],
        "answers":[{"question_id":question["questions"][0]["id"], "labels":["next"]}]
    })).await.unwrap();
    assert!(rig.tools("parent").call("send_message", json!({"chat":"idle", "text":"more"})).await.is_err());
    assert_eq!(tools.call("take_over_children", json!({"from":"parent"})).await.unwrap()["children"], json!([]));
    for id in ["side", "branch", "archived"] {
        assert_eq!(rig.core.workspace.chat(id).unwrap().unwrap().parent_chat_id.as_deref(), Some("parent"));
    }
    rig.stage.open("running");
    rig.until("both report here", |r| {
        r.wakes_at("new-parent").iter().flat_map(|(n, _)| &n.tasks)
            .filter(|t| t.status == DelegatedStatus::Completed).count() == 2
    }).await;
    assert!(rig.wakes_at("new-parent").iter().any(|(_, body)| body.contains("answered next")));
    assert!(rig.wakes().is_empty());
    assert_eq!(rig.stage.prompts.lock().unwrap().iter()
        .filter(|p| p.as_str() == "ask" || p.as_str() == "hold running").count(), 2);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_result_survives_followup() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    let tools = rig.destination();
    rig.child("kid", HarnessId::Codex, &rig.core.device_id);
    rig.child("idle", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("kid", HarnessId::Codex, "first answer", "always").await;
    rig.until("the result is saved", |r| {
        r.core.sessions.delegations().of_parent("parent").iter()
            .any(|t| t.result.as_deref() == Some("ok first answer") && t.status.is_settled())
    }).await;
    let reply = tools.call("take_over_children", json!({"from":"parent"})).await.unwrap();
    assert_eq!(reply["children"].as_array().unwrap().len(), 2);
    assert!(reply["children"].as_array().unwrap().iter().any(|c| c["result"] == "ok first answer"));
    assert_eq!(rig.core.sessions.delegations().of_parent("new-parent")[0].delivery_state, DeliveryState::Acknowledged);
    rig.listed_here("kid").await;
    tools.call("send_message", json!({"chat":"kid", "text":"hold followup"})).await.unwrap();
    rig.stage.open("followup");
    rig.until("new work reports here", |r| {
        r.wakes_at("new-parent").iter().any(|(_, body)| body.contains("result followup"))
    }).await;
    assert!(!rig.wakes_at("new-parent").iter().any(|(_, body)| body.contains("ok first answer")));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keeps_inherited_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    let tools = rig.destination();
    rig.core.workspace.set_chat_cwd("parent", folder.path().to_str().unwrap()).unwrap();
    let created = rig.tools("parent").call("create_chat",
        json!({"harness":"opencode", "prompt":"hold folder"})).await.unwrap();
    let child = created["chatId"].as_str().unwrap();
    let row = rig.core.workspace.chat(child).unwrap().unwrap();
    assert!(row.space_id.is_none());
    assert_eq!(row.cwd.as_deref(), folder.path().to_str());
    rig.until("inherited work runs", |r| r.status_of(child) == Some(SessionStatus::Working)).await;
    tools.call("take_over_children", json!({"from":"parent"})).await.unwrap();
    rig.rpc(methods::MUTATE, json!({"op":"deleteChat", "chatId":"parent"})).await.unwrap();
    assert!(rig.core.workspace.chat(child).unwrap().is_some());
    rig.stage.open("folder");
    rig.until("the child finishes", |r| r.status_of(child) == Some(SessionStatus::Idle)).await;
    tools.call("send_message", json!({"chat":child,"text":"folder followup"})).await.unwrap();
    rig.until("a follow-up runs in the inherited folder", |r| {
        r.stage.cwds.lock().unwrap().iter()
            .any(|(prompt, cwd)| prompt == "folder followup" && cwd == folder.path().to_str().unwrap())
    }).await;
    rig.until("the follow-up reports here", |r| {
        r.wakes_at("new-parent").iter().any(|(_, body)| body.contains("ok folder follo"))
    }).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn respects_access() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    let tools = rig.destination();
    rig.child("allowed", HarnessId::Codex, &rig.core.device_id);
    rig.child("stronger", HarnessId::Codex, &rig.core.device_id);
    let mut narrow = config(HarnessId::Mock);
    narrow.access = AccessMode::Supervised;
    rig.core.workspace.set_chat_config("new-parent", &narrow).unwrap();
    narrow.harness = HarnessId::Codex;
    rig.core.workspace.set_chat_config("allowed", &narrow).unwrap();
    let service = zeron_rpc::agent_service(rig.core.rpc_service(), "new-parent".into());
    assert!(zeron_rpc::memory_client(service).call(methods::TAKE_OVER_CHILDREN,
        json!({"chatId":"parent", "from":"new-parent"})).await.is_err());
    for id in ["allowed", "stronger"] {
        rig.delegate(id, HarnessId::Codex, &format!("hold {id}"), "always").await;
    }
    let error = tools.call("take_over_children", json!({"from":"parent"})).await.unwrap_err();
    assert!(error.contains("stronger"), "{error}");
    assert_eq!(rig.core.sessions.delegations().of_parent("parent").len(), 2);
    assert!(rig.core.sessions.delegations().of_parent("new-parent").is_empty());
    for id in ["allowed", "stronger"] {
        assert_eq!(rig.core.workspace.chat(id).unwrap().unwrap().parent_chat_id.as_deref(), Some("parent"));
    }
    rig.core.shutdown().await;
}
