use std::sync::Arc;

#[path = "support/turn_harness.rs"]
mod turn_harness;
use turn_harness::{Stage, done, request, steered, text, wait_for};

use async_trait::async_trait;
use futures::stream::BoxStream;
use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, SessionDoc, SessionMessageEntry, TurnMark, TurnOutcome,
};
use zeron_engine::{EngineCore, HarnessRegistry, RunJournal};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SessionStatus, SteeringMode,
};
use zeron_sync::DocsStore;

const CHAT: &str = "turn-marks";
const DEVICE: &str = "turn-device";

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

fn started() -> AgentEvent {
    turn_harness::started("/tmp")
}

fn assemble(dir: &std::path::Path, stage: Arc<Stage>) -> EngineCore {
    turn_harness::assemble(dir, stage, true)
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
    core.workspace.create_chat(CHAT, None, Some(&core.device_id), None, Some("/tmp".into())).unwrap();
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

#[tokio::test]
async fn a_stopped_turn_keeps_its_runtime_for_the_next_turn() {
    let (_dir, core, stage) = begin().await;
    stage.send(text("partial"));
    wait_for(|| entries(&core).iter().any(|entry| entry.parts.iter().any(|part| {
        matches!(part, MessagePart::Text { text, .. } if text == "partial")
    }))).await;
    assert!(core.sessions.stop_turn(CHAT).await.unwrap());
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).is_none()).await;
    assert!(core.sessions.has_run(CHAT));
    let first = reply_id(&core, "partial");
    assert_eq!(marks(&core), vec![(first.clone(), mark("u1", TurnOutcome::Interrupted))]);

    queue_steer(&core, &stage).await;
    stage.send(steered());
    stage.send(text("next answer"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 2 && core.sessions.running_turn(CHAT).is_none()).await;
    assert_eq!(marks(&core), vec![
        (first, mark("u1", TurnOutcome::Interrupted)),
        ("a2".into(), mark("u2", TurnOutcome::Completed)),
    ]);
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
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).as_deref() == Some("u2")).await;
    let first = reply_id(&core, "first");
    assert_eq!(marks(&core), vec![(first.clone(), mark("u1", TurnOutcome::Completed))]);
    stage.send(steered());
    stage.send(text("second"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 2).await;
    assert_eq!(marks(&core), vec![
        (first, mark("u1", TurnOutcome::Completed)),
        ("a2".into(), mark("u2", TurnOutcome::Completed)),
    ]);
    core.shutdown().await;
}

async fn snapshot(core: &EngineCore, target: &str, through: Option<&str>) -> Vec<SessionMessageEntry> {
    zeron_rpc::memory_client(core.rpc_service()).call(zeron_rpc::methods::CREATE_FROM_HISTORY, serde_json::json!({
        "chatId": target, "sourceChatId": CHAT, "mode": if through.is_some() { "branch" } else { "side" },
        "throughEntryId": through,
    })).await.unwrap();
    core.doc_host.open(target).unwrap().doc().read_entries().unwrap()
}

#[tokio::test]
async fn a_cancelled_third_opener_stays_out_of_both_older_response_snapshots() {
    let dir = tempfile::tempdir().unwrap();
    let core = assemble(dir.path(), Arc::new(Stage::default()));
    core.workspace.create_chat(CHAT, None, Some(&core.device_id), None, Some("/tmp".into())).unwrap();
    let source = core.doc_host.open(CHAT).unwrap();
    // Queued users are durable before the older replies are flushed. Restore
    // that exact transcript and exercise the public history RPC for each reply.
    for (id, role, turn) in [
        ("u1", MessageRole::User, None),
        ("u2", MessageRole::User, None),
        ("u3", MessageRole::User, Some(mark("u3", TurnOutcome::Interrupted))),
        ("a1", MessageRole::Assistant, Some(mark("u1", TurnOutcome::Completed))),
        ("a2", MessageRole::Assistant, Some(mark("u2", TurnOutcome::Completed))),
    ] {
        source.doc().push_message(&SessionMessageEntry {
            id: id.into(), role, turn, status: Some(MessageStatus::Complete),
            parts: vec![MessagePart::Text { id: "t0".into(), text: id.into() }],
            created_at: 0, device_id: core.device_id.clone(), continuation_of: None,
            duration_ms: None, context_omitted: None,
        }).unwrap();
    }
    for (target, through, expected) in [
        ("first", Some("a1"), vec!["u1", "a1"]),
        ("second", Some("a2"), vec!["u1", "u2", "a1", "a2"]),
        ("side", None, vec!["u1", "u2", "a1", "a2"]),
    ] {
        let copied = snapshot(&core, target, through).await;
        assert_eq!(copied[..copied.len() - 1].iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(), expected);
    }
    // A later continuation reuses u1. Its opener must remain in an a2 snapshot,
    // while u3 must still be excluded despite that recovery's later mark.
    source.doc().push_message(&SessionMessageEntry {
        id: "recovery".into(), role: MessageRole::Assistant,
        turn: Some(mark("u1", TurnOutcome::Completed)), status: Some(MessageStatus::Complete),
        parts: vec![MessagePart::Text { id: "t0".into(), text: "continued".into() }],
        created_at: 0, device_id: core.device_id.clone(), continuation_of: None,
        duration_ms: None, context_omitted: None,
    }).unwrap();
    let copied = snapshot(&core, "before-recovery", Some("a2")).await;
    assert_eq!(copied[..copied.len() - 1].iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(),
        ["u1", "u2", "a1", "a2"]);
    core.shutdown().await;
}

#[tokio::test]
async fn queued_users_before_the_reply_stay_out_of_its_branch_even_after_stop() {
    for confirmed in [false, true] {
        let (dir, core, stage) = begin().await;
        let journal = RunJournal::open(dir.path().join("orgs/dev-org/dev-user/journals")).unwrap();
        core.sessions.steer(CHAT, "next", Some("u2".into())).await.unwrap();
        core.sessions.steer(CHAT, "later", Some("u3".into())).await.unwrap();
        stage.send(text("first"));
        stage.send(done(DoneStatus::Completed));
        wait_for(|| journal.turn_opener(CHAT).as_deref() == Some("u2")).await;
        let first = reply_id(&core, "first");
        let expected = ["u1", first.as_str()];
        let side = snapshot(&core, "busy", None).await;
        assert_eq!(side[..side.len() - 1].iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), expected);
        assert!(matches!(&side.last().unwrap().parts[0], MessagePart::Fork {
            running_request: Some(prompt), ..
        } if prompt == "next"));
        if confirmed {
            stage.send(steered());
        }
        let branch = snapshot(&core, "before-stop", Some(&first)).await;
        assert_eq!(&branch[..branch.len() - 1], &side[..side.len() - 1]);
        assert!(core.sessions.stop_turn(CHAT).await.unwrap());
        assert_eq!(core.sessions.running_turn(CHAT), None);
        assert_eq!(journal.turn_opener(CHAT), None);
        assert_eq!(marks(&core), vec![
            ("u2".into(), mark("u2", TurnOutcome::Interrupted)),
            (first.clone(), mark("u1", TurnOutcome::Completed)),
        ]);
        let stopped = snapshot(&core, "after-stop", Some(&first)).await;
        assert_eq!(&stopped[..stopped.len() - 1], &side[..side.len() - 1]);
        core.shutdown().await;
    }
}

#[tokio::test]
async fn an_early_queued_mark_cannot_expose_a_partial_or_create_an_empty_branch() {
    for outcome in [TurnOutcome::Interrupted, TurnOutcome::Completed] {
        let (_dir, core, stage) = begin().await;
        stage.send(text("partial"));
        // Split the first response before the next user is queued. The later
        // segment is physically after that user, although it belongs to u1.
        stage.send(steered());
        wait_for(|| entries(&core).iter().any(|entry| entry.role == MessageRole::Assistant
            && entry.status == Some(MessageStatus::Complete))).await;
        let partial = reply_id(&core, "partial");
        queue_steer(&core, &stage).await;
        stage.send(text("first"));
        stage.send(done(DoneStatus::Completed));
        wait_for(|| core.sessions.running_turn(CHAT).as_deref() == Some("u2")
            && marks(&core).len() == 1).await;
        let first = reply_id(&core, "first");
        let before = snapshot(&core, "before-empty", Some(&first)).await;
        if outcome == TurnOutcome::Interrupted {
            assert!(core.sessions.stop_turn(CHAT).await.unwrap());
        } else {
            stage.send(steered());
            stage.send(done(DoneStatus::Completed));
        }
        wait_for(|| marks(&core).len() == 2 && core.sessions.running_turn(CHAT).is_none()).await;
        let raw = entries(&core);
        let turns = zeron_doc::turns(&raw, None);
        assert_eq!(turns.iter().map(|turn| (turn.opened_by.as_deref(), turn.outcome)).collect::<Vec<_>>(), [
            (Some("u1"), Some(TurnOutcome::Completed)),
            (Some("u2"), Some(outcome)),
        ]);
        let after = snapshot(&core, "after-empty", Some(&first)).await;
        let side = snapshot(&core, "side-empty", None).await;
        assert_eq!(&after[..after.len() - 1], &before[..before.len() - 1]);
        assert_eq!(&side[..side.len() - 1], &before[..before.len() - 1]);
        for id in [partial.as_str(), "u2"] {
            let error = zeron_rpc::memory_client(core.rpc_service()).call(zeron_rpc::methods::CREATE_FROM_HISTORY,
                serde_json::json!({"chatId": format!("invalid-{id}"), "sourceChatId": CHAT,
                    "mode": "branch", "throughEntryId": id})).await.unwrap_err();
            assert!(error.to_string().contains("Only a completed response"));
        }
        let watch = core.doc_host.open(CHAT).unwrap().watch_messages();
        assert!(watch.borrow().entries.iter().find(|entry| entry.id == partial).unwrap().turn.is_none());
        core.shutdown().await;
    }
}

#[tokio::test]
async fn an_empty_continuation_clears_its_durable_opener() {
    let (dir, core, stage) = begin().await;
    let journal = RunJournal::open(dir.path().join("orgs/dev-org/dev-user/journals")).unwrap();
    stage.send(text("first"));
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1 && core.sessions.running_turn(CHAT).is_none()).await;
    stage.send(steered());
    wait_for(|| journal.turn_opener(CHAT).as_deref() == Some("u1")).await;
    stage.send(done(DoneStatus::Completed));
    wait_for(|| core.sessions.running_turn(CHAT).is_none()).await;
    assert!(journal.turn_opener(CHAT).is_none());
    assert_eq!(marks(&core).len(), 1);
    core.shutdown().await;
}

#[tokio::test]
async fn a_warm_send_is_visible_and_stoppable_before_confirmation() {
    for dispatch in [true, false] {
        let (dir, core, stage) = begin().await;
        let journal = RunJournal::open(dir.path().join("orgs/dev-org/dev-user/journals")).unwrap();
        stage.send(text("first"));
        stage.send(done(DoneStatus::Completed));
        wait_for(|| !core.sessions.turn_in_flight(CHAT) && marks(&core).len() == 1).await;
        if dispatch {
            queue_steer(&core, &stage).await;
        } else {
            core.sessions.steer(CHAT, "work", Some("u2".into())).await.unwrap();
        }
        assert_eq!(core.sessions.running_turn(CHAT).as_deref(), Some("u2"));
        assert_eq!(journal.turn_opener(CHAT).as_deref(), Some("u2"));
        let side = snapshot(&core, "warm", None).await;
        assert!(matches!(&side.last().unwrap().parts[0], MessagePart::Fork {
            running_request: Some(prompt), ..
        } if prompt == "work"));
        if dispatch {
            assert!(core.sessions.stop_turn(CHAT).await.unwrap());
        } else {
            assert!(core.sessions.interrupt(CHAT).await.unwrap());
        }
        assert_eq!(core.sessions.running_turn(CHAT), None);
        assert_eq!(journal.turn_opener(CHAT), None);
        assert_eq!(marks(&core)[1], ("u2".into(), mark("u2", TurnOutcome::Interrupted)));
        core.shutdown().await;
    }
}

#[tokio::test]
async fn legacy_side_chat_requires_an_assistant_response() {
    let (_dir, core, stage) = begin().await;
    stage.send(done(DoneStatus::Completed));
    wait_for(|| marks(&core).len() == 1).await;
    let error = zeron_rpc::memory_client(core.rpc_service()).call(zeron_rpc::methods::FORK_SIDE_CHAT,
        serde_json::json!({"chatId": "legacy", "sourceChatId": CHAT})).await.unwrap_err();
    assert!(error.to_string().contains("Wait for a completed response"));
    assert!(core.workspace.chat("legacy").unwrap().is_none());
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
