use std::sync::Arc;

#[path = "support/turn_harness.rs"]
mod turn_harness;
use turn_harness::{Stage, done, request, steered, text, wait_for};

use zeron_doc::{MessagePart, MessageRole, SessionMessageEntry, TurnOutcome};
use zeron_engine::{EngineCore, RunJournal};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId};

const CHAT: &str = "turn-checkpoints";

fn started() -> AgentEvent {
    turn_harness::started("/provider-work")
}

fn assemble(dir: &std::path::Path, stage: Arc<Stage>) -> EngineCore {
    turn_harness::assemble(dir, stage, false)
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
async fn stopping_the_runtime_discards_its_pending_checkpoint() {
    let (dir, core, stage) = begin().await;
    stage.send(AgentEvent::Checkpoint { id: "not-completed".into() });
    stage.send(text("partial"));
    wait_for(|| entries(&core).iter().any(|entry| entry.parts.iter().any(|part| {
        matches!(part, MessagePart::Text { text, .. } if text == "partial")
    }))).await;
    assert!(core.sessions.interrupt(CHAT).await.unwrap());
    wait_for(|| marked(&core).is_some()).await;
    assert!(!core.sessions.has_run(CHAT));
    let entry = marked(&core).unwrap();
    assert_eq!(entry.turn.unwrap().outcome, TurnOutcome::Interrupted);
    core.shutdown().await;
    assert_eq!(journal(&dir).checkpoint(CHAT, &entry.id).unwrap(), None);
    assert!(!dir.path().join("orgs/dev-org/dev-user/journals").join(format!("{CHAT}.checkpoints")).exists());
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
async fn a_late_steer_without_more_output_checkpoints_the_physically_last_reply() {
    let (dir, core, stage) = begin().await;
    core.sessions.dispatch(CHAT, HarnessId::Mock, request(), Some("u2".into())).await.unwrap();
    stage.send(text("first"));
    stage.send(steered());
    stage.send(done(DoneStatus::Completed));
    stage.send(AgentEvent::Checkpoint { id: "last-leaf".into() });
    let journal = journal(&dir);
    wait_for(|| marked(&core).is_some()).await;
    let reply = marked(&core).unwrap();
    assert_eq!(reply.role, MessageRole::Assistant);
    assert_eq!(reply.turn.unwrap().opened_by, "u1");
    wait_for(|| journal.checkpoint(CHAT, &reply.id).unwrap().is_some()).await;
    assert_eq!(journal.checkpoint(CHAT, "u2").unwrap(), None);
    core.shutdown().await;
}

#[tokio::test]
async fn a_promoted_send_does_not_claim_the_previous_turns_late_checkpoint() {
    let (dir, core, stage) = begin().await;
    core.sessions.steer(CHAT, "next", Some("u2".into())).await.unwrap();
    stage.send(text("first"));
    stage.send(done(DoneStatus::Completed));
    stage.send(AgentEvent::Checkpoint { id: "first-leaf".into() });
    stage.send(steered());
    stage.send(text("second"));
    stage.send(done(DoneStatus::Completed));
    let journal = journal(&dir);
    wait_for(|| entries(&core).iter().filter(|entry| entry.turn.is_some()).count() == 2).await;
    assert_eq!(journal.checkpoint(CHAT, &marked(&core).unwrap().id).unwrap().unwrap().checkpoint, "first-leaf");
    assert_eq!(journal.checkpoint(CHAT, "a2").unwrap(), None);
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
