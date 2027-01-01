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
    /// A wake with results ends in an error, as a Parent chat out of quota.
    fail_wakes: std::sync::atomic::AtomicBool,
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

async fn play(
    stage: &Stage,
    prompt: &str,
    tx: &mpsc::Sender<Result<AgentEvent, HarnessError>>,
    controls: &mut RunControls,
) -> bool {
    stage.prompts.lock().unwrap().push(prompt.to_owned());
    if prompt.starts_with("[Zeron delegated results") && stage.fail_wakes.load(std::sync::atomic::Ordering::SeqCst) {
        let _ = tx.send(Ok(done(DoneStatus::Errored, Some("usage limit reached".into())))).await;
        return false;
    }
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
        if name.starts_with("fail") {
            let _ = tx.send(Ok(done(DoneStatus::Errored, Some("usage limit reached".into())))).await;
            return false;
        }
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
        self.stage.cwds.lock().unwrap().push((request.prompt.clone(), request.cwd.clone()));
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
        self.child_of("parent", id, harness, device);
    }

    fn child_of(&self, parent: &str, id: &str, harness: HarnessId, device: &str) {
        self.core
            .workspace
            .create_chat_hosted(
                id,
                (device == self.core.device_id).then_some("space-delegation"),
                Some(device),
                None,
                Some(config(harness)),
                Some(std::env::temp_dir().display().to_string()),
                Some(parent.into()),
                Some(ChildKind::Subagent),
            )
            .unwrap();
    }

    /// Another top-level chat, one that can take over Child chats.
    fn top(&self, id: &str, config: ChatConfig) {
        self.core
            .workspace
            .create_chat(id, None, Some(&self.core.device_id), Some(config), Some(std::env::temp_dir().display().to_string()))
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
        self.delegate_from("parent", child, harness, prompt, wake).await
    }

    async fn delegate_from(&self, parent: &str, child: &str, harness: HarnessId, prompt: &str, wake: &str) -> String {
        let message_id = uuid::Uuid::new_v4().to_string();
        let task = self
            .rpc(
                methods::REGISTER_DELEGATED_TASK,
                json!({ "chatId": parent, "childChatId": child, "messageId": message_id, "title": child, "completionWake": wake }),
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
        self.wakes_of("parent")
    }

    fn wakes_of(&self, chat: &str) -> Vec<(WakeNotice, String)> {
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

    /// `to`'s agent takes over `from`'s Child chats, through the engine's gate.
    async fn take_over(&self, to: &str, from: &str, children: Option<&[&str]>) -> Result<Value, String> {
        zeron_rpc::memory_client(zeron_rpc::agent_service(self.core.rpc_service(), to.into()))
            .call(methods::TAKE_OVER_CHILDREN, json!({ "chatId": to, "from": from, "children": children }))
            .await
            .map_err(|e| e.to_string())
    }

    fn parent_of(&self, chat: &str) -> Option<String> {
        self.core.workspace.chat(chat).unwrap().unwrap().parent_chat_id
    }

    fn tasks_of(&self, parent: &str) -> Vec<zeron_proto::DelegatedTask> {
        self.core.sessions.delegations().of_parent(parent)
    }

    fn results_in(&self, chat: &str, needle: &str) -> usize {
        self.wakes_of(chat).iter().map(|(_, body)| body.matches(needle).count()).sum()
    }

    fn ran(&self, prompt: &str) -> usize {
        self.stage.prompts.lock().unwrap().iter().filter(|p| *p == prompt).count()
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

// Taking over Child chats: docs/delegation.md, "Taking over Child chats".

fn two_parents(dir: &Path) -> Rig {
    let rig = Rig::new(dir, true);
    rig.top("b", config(HarnessId::Mock));
    rig
}

fn ids(report: &Value) -> Vec<String> {
    report["children"].as_array().unwrap().iter().map(|c| c["chatId"].as_str().unwrap().to_owned()).collect()
}

fn child_in<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["children"].as_array().unwrap().iter().find(|c| c["chatId"] == id).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v01_a_parent_out_of_quota_hands_running_finished_and_asking_children_over() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    let slow = Timing { coalesce: Duration::from_secs(600), question_grace: Duration::from_secs(600), ..fast() };
    rig.core.sessions.delegations().set_timing(slow);
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.child("c2", HarnessId::Codex, &rig.core.device_id);
    rig.child("c3", HarnessId::Opencode, &rig.core.device_id);
    rig.send("parent", HarnessId::Mock, "hold fail-main");
    rig.until("the parent works", |r| r.status_of("parent") == Some(SessionStatus::Working)).await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.delegate("c2", HarnessId::Codex, "quick c2", "always").await;
    rig.delegate("c3", HarnessId::Opencode, "ask", "always").await;
    rig.stage.open("fail-main");
    rig.until("the parent's turn fails and its children stand as they should", |r| {
        let tasks = r.tasks_of("parent");
        let of = |c: &str| tasks.iter().find(|t| t.child_chat_id == c).unwrap().clone();
        r.status_of("parent") == Some(SessionStatus::Errored)
            && of("c1").status == DelegatedStatus::Running
            && of("c2").status == DelegatedStatus::Completed
            && of("c2").result.is_some()
            && of("c3").status == DelegatedStatus::AwaitingInput
            && of("c3").input.is_some()
    })
    .await;
    assert!(rig.wakes().is_empty());

    let report = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(ids(&report), ["c1", "c2", "c3"]);
    assert_eq!(child_in(&report, "c1")["status"], "running");
    assert_eq!(child_in(&report, "c2")["assignments"][0]["asked"], "quick c2");
    let asked = &child_in(&report, "c3")["question"];
    assert_eq!(asked["questions"][0]["question"], "Which branch?");
    let c2 = rig.tasks_of("b").into_iter().find(|t| t.child_chat_id == "c2").unwrap();
    assert_eq!(report["due"], json!([{ "taskId": c2.task_id, "childChatId": "c2" }]));
    for c in ["c1", "c2", "c3"] {
        assert_eq!(rig.parent_of(c).as_deref(), Some("b"));
    }
    rig.core.sessions.delegations().set_timing(fast());
    rig.until("c2's result reaches the new Parent chat", |r| r.results_in("b", "ok quick c2") == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        rig.wakes_of("b").iter().all(|(n, _)| n.kind == WakeKind::Results),
        "c3's question was told in the tool's reply: {:?}",
        rig.wakes_of("b")
    );
    answer(&rig, "c3", "main").await;
    rig.stage.open("c1");
    rig.until("then what's left comes in", |r| {
        r.results_in("b", "result c1") == 1 && r.results_in("b", "answered main") == 1
    })
    .await;
    assert_eq!((rig.ran("hold c1"), rig.ran("quick c2"), rig.ran("ask")), (1, 1, 1), "no child ran again");
    assert!(rig.wakes().is_empty(), "the old Parent chat is woken by none of it");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v02_a_result_whose_turn_failed_goes_to_the_new_parent_marked_as_maybe_seen() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.parent_parked().await;
    rig.stage.fail_wakes.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.stage.open("c1");
    rig.until("the wake reaches the parent and its turn fails", |r| {
        r.wakes().len() == 1
            && r.tasks_of("parent")[0].delivery_state == DeliveryState::Acknowledged
            && r.status_of("parent") == Some(SessionStatus::Errored)
    })
    .await;
    rig.stage.fail_wakes.store(false, std::sync::atomic::Ordering::SeqCst);
    let report = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(report["due"][0]["mayHaveSeen"], true, "{report}");
    rig.until("it reaches the new Parent chat", |r| r.results_in("b", "result c1") == 1).await;
    assert!(rig.wakes_of("b")[0].1.contains("may already have seen this result"));
    rig.until("and is told there", |r| r.tasks_of("b")[0].delivery_state == DeliveryState::Acknowledged).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v03_a_result_the_old_parent_finished_with_isnt_sent_again() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "quick", "always").await;
    rig.parent_parked().await;
    rig.finished().await;
    assert_eq!(rig.wakes().len(), 1);
    let report = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(ids(&report), ["c1"], "an idle Child chat comes too");
    assert!(report.get("due").is_none(), "{report}");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(rig.wakes_of("b").is_empty());
    assert_eq!(rig.tasks_of("b")[0].delivery_state, DeliveryState::Acknowledged);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v04_stopping_archiving_and_deleting_the_old_parent_leave_moved_children_alone() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.until("c1 works", |r| r.status_of("c1") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    rig.take_over("b", "parent", None).await.unwrap();
    rig.core.doc_host.queue_command("parent", SessionCommandPayload::Interrupt {}).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    rig.core.workspace.set_chat_archived("parent", true).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    rig.rpc(methods::MUTATE, json!({ "op": "deleteChat", "chatId": "parent" })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(rig.status_of("c1"), Some(SessionStatus::Working), "it goes on");
    assert!(!rig.core.workspace.chat_deleted("c1"));
    let commands = rig.core.doc_host.open("c1").unwrap().doc().read_commands().unwrap();
    assert!(!commands.iter().any(|c| matches!(c.payload, SessionCommandPayload::Interrupt {})));
    rig.stage.open("c1");
    rig.until("its result reaches the new Parent chat", |r| r.results_in("b", "result c1") == 1).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v05_a_wake_on_its_way_to_the_old_parent_doesnt_mark_the_new_ones_ledger() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    let tasks = rig.core.sessions.delegations();
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.parent_parked().await;
    tasks.hold_wakes("parent", true);
    tasks.hold_wakes("b", true);
    rig.stage.open("c1");
    rig.until("a wake to the old Parent chat is under way", |r| {
        r.tasks_of("parent").first().is_some_and(|t| t.delivery_state == DeliveryState::Delivered)
    })
    .await;
    let old = rig.tasks_of("parent")[0].delivery_message_id.clone().unwrap();
    rig.take_over("b", "parent", None).await.unwrap();
    let handed = |r: &Rig| {
        r.tasks_of("b").first().is_some_and(|t| {
            t.delivery_state == DeliveryState::Delivered && t.delivery_message_id.as_ref().is_some_and(|m| *m != old)
        })
    };
    rig.until("the new Parent chat's wake is under way", &handed).await;
    tasks.hold_wakes("parent", false);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(rig.wakes().is_empty(), "the old wake isn't sent: what it held moved");
    assert!(handed(&rig), "and it left the new Parent chat's ledger alone: {:?}", rig.tasks_of("b"));
    tasks.hold_wakes("b", false);
    rig.until("the new Parent chat receives it", |r| r.results_in("b", "result c1") == 1).await;
    assert!(rig.wakes_of("b")[0].1.contains("may already have seen this result"));
    rig.until("and it's told there", |r| r.tasks_of("b")[0].delivery_state == DeliveryState::Acknowledged).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v06_results_due_wait_for_the_turn_that_took_them_over() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "quick", "always").await;
    rig.until("c1 is done", |r| r.tasks_of("parent")[0].status == DelegatedStatus::Completed).await;
    rig.send("b", HarnessId::Mock, "hold b-work");
    rig.until("the new Parent chat is in its turn", |r| r.status_of("b") == Some(SessionStatus::Working)).await;
    let report = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(report["due"].as_array().unwrap().len(), 1);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(rig.wakes_of("b").is_empty(), "nothing cuts into its turn");
    assert_eq!(rig.ran("hold b-work"), 1);
    rig.stage.open("b-work");
    rig.until("it's woken once its turn is over", |r| r.results_in("b", "ok quick") == 1).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v07_a_take_over_cut_off_after_its_record_is_finished_on_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    let tasks = rig.core.sessions.delegations();
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "quick", "always").await;
    rig.until("c1 is done", |r| r.tasks_of("parent")[0].status == DelegatedStatus::Completed).await;
    tasks.hold_wakes("b", true);
    tasks.halt_after_commit(true);
    rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"), "the rows weren't reached");
    assert_eq!(rig.tasks_of("b").len(), 1, "the ledger was");
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);

    let rig = Rig::watch(assemble(dir.path(), &stage, true), stage);
    rig.until("the rows are done", |r| r.parent_of("c1").as_deref() == Some("b")).await;
    rig.until("the result is sent", |r| r.results_in("b", "ok quick") == 1).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(rig.wakes_of("b").len(), 1, "once");
    assert!(rig.wakes().is_empty());
    assert!(rig.core.sessions.delegations().moves()[0].rows_done);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v08_a_take_over_the_ledger_couldnt_save_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "quick", "always").await;
    rig.until("c1 is done", |r| r.tasks_of("parent")[0].status == DelegatedStatus::Completed).await;
    let blocker = find(dir.path(), "delegated-tasks.json").with_extension("json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    let error = rig.take_over("b", "parent", None).await.unwrap_err();
    assert!(error.contains("STORAGE_FAILURE") && error.contains("nothing moved"), "{error}");
    assert_eq!(rig.tasks_of("parent").len(), 1);
    assert!(rig.tasks_of("b").is_empty());
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"));
    assert!(rig.core.sessions.delegations().moves().is_empty());
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(rig.wakes_of("b").is_empty());
    std::fs::remove_dir(&blocker).unwrap();
    rig.take_over("b", "parent", None).await.expect("once it saves, it moves");
    rig.until("then the result comes", |r| r.results_in("b", "ok quick") == 1).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn v09_two_take_overs_of_one_child_have_one_winner_and_the_other_moves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.top("b2", config(HarnessId::Mock));
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.child("c2", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.delegate("c2", HarnessId::Codex, "hold c2", "always").await;
    let tasks = rig.core.sessions.delegations();
    let call = |to: &'static str, children: Value| {
        let service = rig.core.rpc_service();
        tokio::spawn(async move {
            zeron_rpc::memory_client(zeron_rpc::agent_service(service, to.into()))
                .call(methods::TAKE_OVER_CHILDREN, json!({ "chatId": to, "from": "parent", "children": children }))
                .await
                .map_err(|e| e.to_string())
        })
    };
    tasks.hold_commits(true);
    let first = call("b", json!(["c1"]));
    rig.until("the first take-over is about to commit", |_| tasks.commit_held()).await;
    let second = call("b2", json!(["c1", "c2"]));
    tokio::time::sleep(Duration::from_millis(300)).await;
    tasks.hold_commits(false);
    let (one, two) = (first.await.unwrap(), second.await.unwrap());
    assert!(one.is_ok(), "{one:?}");
    assert!(two.as_ref().is_err_and(|e| e.contains("NOT_A_CHILD")), "the overlapping one is refused: {two:?}");
    assert_eq!(rig.parent_of("c1").as_deref(), Some("b"));
    assert_eq!(rig.parent_of("c2").as_deref(), Some("parent"), "the loser moves none of its list");
    assert_eq!(rig.tasks_of("parent").len(), 1);
    assert_eq!(rig.core.sessions.delegations().moves().len(), 1);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v10_taken_back_the_first_parent_owns_it_again_and_alone_gets_the_result() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    let task = rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.until("c1 works", |r| r.status_of("c1") == Some(SessionStatus::Working)).await;
    rig.parent_parked().await;
    rig.take_over("b", "parent", None).await.unwrap();
    rig.until("the new Parent chat waits on it, and the old one no more", |r| {
        let waits = |chat: &str| r.core.sessions.session_status(chat).and_then(|s| s.waiting);
        waits("b").is_some_and(|w| w.on.iter().any(|on| on.child_chat_id.as_deref() == Some("c1")))
            && waits("parent").is_none()
    })
    .await;
    let refused = rig
        .rpc(methods::UPDATE_DELEGATED_TASK, json!({ "chatId": "parent", "taskId": task, "action": "cancel" }))
        .await
        .unwrap();
    assert_eq!(refused["ok"], false, "the old Parent chat lost it");
    rig.rpc(methods::REGISTER_DELEGATED_TASK, json!({ "chatId": "parent", "childChatId": "c1", "messageId": "m" }))
        .await
        .unwrap_err();
    rig.take_over("parent", "b", None).await.unwrap();
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"));
    rig.stage.open("c1");
    rig.until("the result reaches it", |r| r.results_in("parent", "result c1") == 1).await;
    rig.delegate("c1", HarnessId::Codex, "second", "always").await;
    rig.until("and so does the work it sends after", |r| r.results_in("parent", "ok second") == 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(rig.results_in("b", "result c1") + rig.results_in("b", "ok second"), 0);
    assert_eq!(rig.results_in("parent", "result c1"), 1);
    assert_eq!(rig.ran("hold c1"), 1);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v11_a_part_of_an_all_group_waits_only_with_what_its_parent_has() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    for c in ["c1", "c2"] {
        rig.child(c, HarnessId::Codex, &rig.core.device_id);
    }
    rig.child_of("b", "kb", HarnessId::Codex, &rig.core.device_id);
    // Neither chat has a message yet, so both groups are the turn "start".
    rig.delegate_from("parent", "c1", HarnessId::Codex, "hold c1", "settledOnly").await;
    rig.delegate_from("parent", "c2", HarnessId::Codex, "hold c2", "settledOnly").await;
    rig.delegate_from("b", "kb", HarnessId::Codex, "hold kb", "settledOnly").await;
    assert!(rig.tasks_of("parent").iter().chain(&rig.tasks_of("b")).all(|t| t.parent_turn_id == "start"));
    rig.until("all run", |r| ["c1", "c2", "kb"].iter().all(|c| r.status_of(c) == Some(SessionStatus::Working))).await;
    rig.take_over("b", "parent", Some(&["c1"])).await.unwrap();
    rig.stage.open("c2");
    rig.until("the old Parent chat's part is whole", |r| r.results_in("parent", "result c2") == 1).await;
    assert_eq!(rig.wakes()[0].0.tasks.len(), 1);
    rig.stage.open("c1");
    rig.until("the moved part is whole on its own", |r| r.results_in("b", "result c1") == 1).await;
    assert_eq!(rig.results_in("b", "result kb"), 0, "the new Parent chat's own group is another");
    rig.stage.open("kb");
    rig.until("its own group in turn", |r| r.results_in("b", "result kb") == 1).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v12_a_child_allowed_more_than_the_new_parent_refuses_the_whole_take_over() {
    let dir = tempfile::tempdir().unwrap();
    let rig = Rig::new(dir.path(), true);
    let narrow = ChatConfig { sandbox: SandboxLevel::ReadOnly, access: AccessMode::Supervised, ..config(HarnessId::Mock) };
    rig.top("b", narrow.clone());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.core
        .workspace
        .create_chat_hosted(
            "c2", Some("space-delegation"), Some(&rig.core.device_id), None,
            Some(ChatConfig { harness: HarnessId::Codex, ..narrow }),
            Some(std::env::temp_dir().display().to_string()), Some("parent".into()), Some(ChildKind::Subagent),
        )
        .unwrap();
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.delegate("c2", HarnessId::Codex, "hold c2", "always").await;
    let error = rig.take_over("b", "parent", None).await.unwrap_err();
    assert!(error.contains("NARROWER_ACCESS") && error.contains("c1") && error.contains("Nothing moved"), "{error}");
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"));
    assert_eq!(rig.parent_of("c2").as_deref(), Some("parent"));
    assert_eq!(rig.tasks_of("parent").len(), 2);
    assert!(rig.core.sessions.delegations().moves().is_empty());
    rig.take_over("b", "parent", Some(&["c2"])).await.expect("the one that fits moves");
    assert_eq!(rig.parent_of("c2").as_deref(), Some("b"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v13_calling_it_twice_reports_the_same_children_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.top("b2", config(HarnessId::Mock));
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.child("c2", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(rig.core.rpc_service(), "b".into()));
    agent
        .call(methods::TAKE_OVER_CHILDREN, json!({ "chatId": "b2", "from": "parent" }))
        .await
        .expect_err("an agent takes over into its own chat only");
    let first = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(ids(&first), ["c1", "c2"]);
    assert!(first.get("alreadyMoved").is_none());
    let task_ids = |r: &Rig| r.tasks_of("b").into_iter().map(|t| t.task_id).collect::<Vec<_>>();
    let tasks = task_ids(&rig);
    let again = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(ids(&again), ids(&first));
    assert_eq!(again["alreadyMoved"], true);
    let named = rig.take_over("b", "parent", Some(&["c2"])).await.unwrap();
    assert_eq!((ids(&named), named["alreadyMoved"].clone()), (vec!["c2".to_owned()], json!(true)));
    assert_eq!(rig.core.sessions.delegations().moves().len(), 1);
    assert_eq!(task_ids(&rig), tasks);
    assert_eq!(rig.tasks_of("parent").len(), 0);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v14_a_child_on_a_device_out_of_reach_moves_and_reports_to_the_new_parent_later() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("far", HarnessId::Codex, "other-device");
    rig.parent_working().await;
    rig.delegate("far", HarnessId::Codex, "hold far", "always").await;
    rig.core.workspace.record_session(&remote_row("far", None, SessionStatus::Working));
    rig.parent_parked().await;
    rig.until("it runs over there", |r| r.tasks_of("parent")[0].status == DelegatedStatus::Running).await;
    let mut quiet = remote_row("far", None, SessionStatus::Working);
    quiet.updated_at -= chrono::Duration::hours(6);
    rig.core.workspace.record_session(&quiet);
    rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(rig.parent_of("far").as_deref(), Some("b"));
    // The network is back: its transcript syncs in, then its row.
    let sent = rig.tasks_of("b")[0].message_id.clone();
    let doc = rig.core.doc_host.open_local("far").unwrap();
    for entry in [
        json!({ "id": sent, "role": "user", "parts": [{ "kind": "text", "id": "t0", "text": "hold far" }],
                "createdAt": 1, "deviceId": "other-device", "status": "complete" }),
        json!({ "id": "far-reply", "role": "assistant", "parts": [{ "kind": "text", "id": "t1", "text": "far result" }],
                "createdAt": 2, "deviceId": "other-device", "status": "complete" }),
    ] {
        doc.doc().push_message(&serde_json::from_value(entry).unwrap()).unwrap();
    }
    rig.core.workspace.record_session(&remote_row("far", Some("turn-1"), SessionStatus::Idle));
    rig.until("its reply reaches the new Parent chat", |r| r.results_in("b", "far result") == 1).await;
    assert!(rig.wakes().is_empty());
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v15_a_new_parent_out_of_quota_hands_them_on_again() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.top("b2", config(HarnessId::Mock));
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.parent_parked().await;
    rig.take_over("b", "parent", None).await.unwrap();
    rig.stage.fail_wakes.store(true, std::sync::atomic::Ordering::SeqCst);
    rig.stage.open("c1");
    rig.until("b receives the result and its turn fails", |r| {
        r.results_in("b", "result c1") == 1
            && r.tasks_of("b")[0].delivery_state == DeliveryState::Acknowledged
            && r.status_of("b") == Some(SessionStatus::Errored)
    })
    .await;
    rig.stage.fail_wakes.store(false, std::sync::atomic::Ordering::SeqCst);
    let report = rig.take_over("b2", "b", None).await.unwrap();
    assert_eq!(report["due"][0]["mayHaveSeen"], true, "{report}");
    assert_eq!(rig.parent_of("c1").as_deref(), Some("b2"));
    rig.until("the result reaches b2", |r| r.results_in("b2", "result c1") == 1).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.results_in("b", "result c1"), 1);
    assert_eq!(rig.ran("hold c1"), 1);
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v16_a_child_finishing_as_it_moves_reports_once_to_the_new_parent() {
    for settled_first in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let rig = two_parents(dir.path());
        rig.child("c1", HarnessId::Codex, &rig.core.device_id);
        // The old Parent chat is busy: nothing of it is woken either way.
        rig.parent_working().await;
        rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
        rig.until("c1 works", |r| r.status_of("c1") == Some(SessionStatus::Working)).await;
        let settled = |r: &Rig| r.core.sessions.delegations().of_parent("parent").iter().chain(&r.tasks_of("b"))
            .any(|t| t.status == DelegatedStatus::Completed && t.result.is_some());
        if settled_first {
            rig.stage.open("c1");
            rig.until("c1's result is in the ledger", settled).await;
            rig.take_over("b", "parent", None).await.unwrap();
        } else {
            rig.take_over("b", "parent", None).await.unwrap();
            rig.stage.open("c1");
        }
        rig.until("the result reaches the new Parent chat", |r| r.results_in("b", "result c1") >= 1).await;
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(rig.results_in("b", "result c1"), 1, "settled first {settled_first}: once");
        assert!(rig.wakes().is_empty());
        rig.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix01_a_row_lost_after_its_move_was_marked_done_is_set_again_on_start() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.take_over("b", "parent", None).await.unwrap();
    assert!(rig.core.sessions.delegations().moves()[0].rows_done);
    // The registry's delayed save never reached the disk.
    rig.core.workspace.set_chat_parent("c1", "parent").unwrap();
    let stage = rig.stage.clone();
    rig.core.shutdown().await;
    drop(rig);
    let rig = Rig::watch(assemble(dir.path(), &stage, true), stage);
    rig.until("the row names the new Parent chat again", |r| r.parent_of("c1").as_deref() == Some("b")).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix01_rows_a_take_over_left_undone_are_finished_while_running() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    let tasks = rig.core.sessions.delegations();
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    tasks.halt_after_commit(true);
    rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"));
    tasks.halt_after_commit(false);
    tasks.set_timing(fast());
    rig.until("the supervisor finishes the rows", |r| r.parent_of("c1").as_deref() == Some("b")).await;
    rig.until("and marks them done", |r| r.core.sessions.delegations().moves()[0].rows_done).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix02_until_the_rows_catch_up_the_ledger_says_whose_child_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.top("b2", config(HarnessId::Mock));
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.core.sessions.delegations().halt_after_commit(true);
    rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"), "the row is behind");
    let named = rig.take_over("b2", "parent", Some(&["c1"])).await.unwrap_err();
    assert!(named.contains("NOT_A_CHILD"), "{named}");
    let all = rig.take_over("b2", "parent", None).await.unwrap_err();
    assert!(all.contains("NOTHING_TO_MOVE"), "{all}");
    rig.rpc(methods::MUTATE, json!({ "op": "deleteChat", "chatId": "parent" })).await.unwrap();
    assert!(!rig.core.workspace.chat_deleted("c1"), "deleting the old Parent chat leaves the new one's child");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix03_a_wake_picked_before_the_move_isnt_sent_to_the_old_parent() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    let tasks = rig.core.sessions.delegations();
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.child("c2", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Codex, "hold c1", "always").await;
    rig.delegate("c2", HarnessId::Codex, "hold c2", "always").await;
    rig.parent_parked().await;
    tasks.hold_wakes("parent", true);
    rig.stage.open("c1");
    rig.stage.open("c2");
    rig.until("one wake to the old Parent chat holds both", |r| {
        let held = r.tasks_of("parent");
        held.len() == 2
            && held.iter().all(|t| t.delivery_state == DeliveryState::Delivered)
            && held[0].delivery_message_id == held[1].delivery_message_id
    })
    .await;
    rig.take_over("b", "parent", Some(&["c1"])).await.unwrap();
    tasks.hold_wakes("parent", false);
    rig.until("a new wake brings the old Parent chat what's still its", |r| r.results_in("parent", "result c2") == 1).await;
    rig.until("and the new one its own", |r| r.results_in("b", "result c1") == 1).await;
    assert_eq!(rig.results_in("parent", "result c1"), 0, "{:?}", rig.wakes());
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix07_a_child_keeps_its_old_parents_folder_after_that_chat_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (a_path, b_path) = (
        a_dir.path().canonicalize().unwrap().display().to_string(),
        b_dir.path().canonicalize().unwrap().display().to_string(),
    );
    let rig = Rig::new(dir.path(), true);
    let device = rig.core.device_id.clone();
    for (id, cwd) in [("pa", &a_path), ("pb", &b_path)] {
        rig.core.workspace.create_chat(id, None, Some(&device), Some(config(HarnessId::Mock)), Some(cwd.clone())).unwrap();
    }
    rig.core
        .workspace
        .create_chat_hosted("kid", None, Some(&device), None, Some(config(HarnessId::Codex)), None, Some("pa".into()), Some(ChildKind::Subagent))
        .unwrap();
    rig.take_over("pb", "pa", None).await.unwrap();
    rig.rpc(methods::MUTATE, json!({ "op": "deleteChat", "chatId": "pa" })).await.unwrap();
    assert!(!rig.core.workspace.chat_deleted("kid"));
    let mut request = run_request(HarnessId::Codex, "go on");
    request.cwd = a_path.clone();
    let id = rig.core.doc_host.queue_command("kid", SessionCommandPayload::Run { request, message_id: "next".into() }).unwrap();
    rig.until("the next run is taken", |r| status(r, &id) != zeron_doc::SessionCommandStatus::Pending).await;
    assert_eq!(status(&rig, &id), zeron_doc::SessionCommandStatus::Applied);
    rig.until("it runs in its old folder", |r| r.stage.cwds.lock().unwrap().iter().any(|(_, cwd)| *cwd == a_path)).await;
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix08_the_report_gives_each_question_as_respond_to_input_answers_it() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Opencode, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("c1", HarnessId::Opencode, "ask", "always").await;
    rig.until("c1 asks", |r| r.tasks_of("parent")[0].input.is_some()).await;
    let report = rig.take_over("b", "parent", None).await.unwrap();
    let asked = &child_in(&report, "c1")["question"];
    let request = rig.tasks_of("b")[0].input.clone().unwrap().request_id;
    assert_eq!(asked["requestId"], request.as_str(), "the one it counts as told");
    assert_eq!(asked["questions"], json!([{ "questionId": "q1", "question": "Which branch?", "options": ["main", "next"] }]));
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(rig.wakes_of("b").is_empty(), "told once, in the reply");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix09_repeating_a_take_over_reports_nothing_that_moved_on_since() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.top("c", config(HarnessId::Mock));
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.take_over("b", "parent", None).await.unwrap();
    rig.take_over("c", "b", None).await.unwrap();
    let again = rig.take_over("b", "parent", None).await.unwrap_err();
    assert!(again.contains("NOTHING_TO_MOVE"), "{again}");
    let named = rig.take_over("b", "parent", Some(&["c1"])).await.unwrap_err();
    assert!(named.contains("NOT_A_CHILD"), "{named}");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix10_an_unrecognised_sandbox_is_refused_and_no_config_is_no_cap() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.core.workspace.create_chat("open", None, Some(&rig.core.device_id), None, Some(std::env::temp_dir().display().to_string())).unwrap();
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    rig.take_over("open", "parent", None).await.expect("a chat without config has no cap");
    rig.core
        .workspace
        .create_chat_hosted(
            "odd", Some("space-delegation"), Some(&rig.core.device_id), None,
            Some(ChatConfig { unrecognized_sandbox: Some("sandbox-of-the-future".into()), ..config(HarnessId::Codex) }),
            Some(std::env::temp_dir().display().to_string()), Some("parent".into()), Some(ChildKind::Subagent),
        )
        .unwrap();
    let refused = rig.take_over("b", "parent", None).await.unwrap_err();
    assert!(refused.contains("NARROWER_ACCESS") && refused.contains("odd"), "{refused}");
    assert_eq!(rig.parent_of("odd").as_deref(), Some("parent"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix11_a_voice_chat_or_one_not_yet_known_is_refused_by_the_engine() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("c1", HarnessId::Codex, &rig.core.device_id);
    let voice = format!("{}x", zeron_proto::voice::ORCHESTRATOR_CHAT_PREFIX);
    rig.top(&voice, config(HarnessId::Mock));
    rig.core.workspace.claim_chat("claimed", Some(&std::env::temp_dir().display().to_string())).unwrap();
    for to in [voice.as_str(), "claimed"] {
        let refused = rig
            .rpc(methods::TAKE_OVER_CHILDREN, json!({ "chatId": to, "from": "parent" }))
            .await
            .unwrap_err();
        assert!(refused.contains("NOT_TOP_LEVEL"), "{to}: {refused}");
    }
    let refused = rig.take_over("b", &voice, None).await.unwrap_err();
    assert!(refused.contains("NOT_TOP_LEVEL"), "{refused}");
    assert_eq!(rig.parent_of("c1").as_deref(), Some("parent"));
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fix12_an_archived_child_with_a_result_due_comes_too() {
    let dir = tempfile::tempdir().unwrap();
    let rig = two_parents(dir.path());
    rig.child("done", HarnessId::Codex, &rig.core.device_id);
    rig.child("idle", HarnessId::Codex, &rig.core.device_id);
    rig.parent_working().await;
    rig.delegate("done", HarnessId::Codex, "quick", "always").await;
    rig.until("its result is in", |r| r.tasks_of("parent")[0].result.is_some()).await;
    for c in ["done", "idle"] {
        rig.core.workspace.set_chat_archived(c, true).unwrap();
    }
    let report = rig.take_over("b", "parent", None).await.unwrap();
    assert_eq!(ids(&report), ["done"], "the archived one with nothing due stays");
    rig.until("its result reaches the new Parent chat", |r| r.results_in("b", "ok quick") == 1).await;
    rig.core.shutdown().await;
}
