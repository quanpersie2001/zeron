use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use serde_json::{Value, json};
use zeron_doc::{ForkKind, MessagePart, MessageRole, MessageStatus, SessionMessageEntry, TurnMark, TurnOutcome};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, Chat, ChildKind, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel, SteeringMode};
use zeron_rpc::methods;

struct Answer {
    gate: Option<Arc<tokio::sync::Semaphore>>,
}

#[async_trait]
impl Harness for Answer {
    fn id(&self) -> HarnessId { HarnessId::Mock }
    fn display_name(&self) -> &str { "History test" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn run(&self, _: RunRequest, controls: RunControls) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let gate = self.gate.clone();
        Ok(futures::stream::once(async move {
            if let Some(gate) = gate {
                tokio::select! {
                    permit = gate.acquire() => permit.unwrap().forget(),
                    _ = controls.interrupt.cancelled() => return Ok(AgentEvent::Done {
                        status: DoneStatus::Interrupted, result: None, error: None, session_id: None,
                    }),
                }
            }
            assert!(!controls.interrupt.is_cancelled(), "forking must not interrupt the source");
            Ok(AgentEvent::TextDelta { text: "A new answer".into() })
        }).chain(futures::stream::iter(vec![Ok(AgentEvent::Done {
            status: DoneStatus::Completed, result: None, error: None, session_id: Some("provider-session".into()),
        })])).boxed())
    }
}

fn engine(path: &std::path::Path, gate: Option<Arc<tokio::sync::Semaphore>>) -> EngineCore {
    let registry = Arc::new(HarnessRegistry::new());
    registry.register(Arc::new(Answer { gate }));
    let core = EngineCore::assemble(path, registry, HarnessId::Mock, None).unwrap();
    core.sessions.set_ipc_port(27699);
    core
}

fn source(core: &EngineCore, id: &str) {
    core.workspace.create_chat(id, None, Some(&core.device_id), None, Some("/tmp".into())).unwrap();
    core.workspace.rename_chat(id, "Original title").unwrap();
}

fn entry(id: &str, role: MessageRole) -> SessionMessageEntry {
    SessionMessageEntry {
        id: id.into(), role,
        parts: vec![MessagePart::Text { id: format!("{id}:text"), text: id.into() }],
        created_at: 1, device_id: "device".into(), status: Some(MessageStatus::Complete),
        continuation_of: None, duration_ms: None, turn: None, context_omitted: None,
    }
}

fn user(id: &str) -> SessionMessageEntry { entry(id, MessageRole::User) }
fn reply(id: &str, opener: &str, outcome: TurnOutcome) -> SessionMessageEntry {
    let mut entry = entry(id, MessageRole::Assistant);
    entry.turn = Some(TurnMark { opened_by: opener.into(), outcome });
    entry
}
fn write(core: &EngineCore, id: &str, entries: &[SessionMessageEntry]) {
    core.doc_host.open(id).unwrap().doc().push_messages(entries).unwrap();
}
fn read(core: &EngineCore, id: &str) -> Vec<SessionMessageEntry> {
    core.doc_host.open(id).unwrap().doc().read_entries().unwrap()
}
async fn rpc(core: &EngineCore, method: &str, params: Value) -> Result<Value, String> {
    zeron_rpc::memory_client(core.rpc_service()).call(method, params).await.map_err(|e| e.to_string())
}
async fn create(core: &EngineCore, id: &str, from: &str, mode: &str, through: Option<&str>) -> Result<Chat, String> {
    let value = rpc(core, methods::CREATE_FROM_HISTORY, json!({
        "chatId": id, "sourceChatId": from, "mode": mode, "throughEntryId": through,
        "targetDeviceId": core.device_id,
    })).await?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}
fn seam(entries: &[SessionMessageEntry]) -> &MessagePart { &entries.last().unwrap().parts[0] }

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None, prompt: prompt.into(), harness: Some(HarnessId::Mock), model: None,
        reasoning: None, model_options: Default::default(), cwd: "/tmp".into(),
        sandbox: SandboxLevel::WorkspaceWrite, auto_approve: true, access: Default::default(),
        plan: false, code_mode: false, zeron_mcp_only: false, resume: None, attachments: vec![],
        worktree: None, env: Default::default(), extra_mcp: vec![], system_instructions: None,
        disable_native_subagents: false,
    }
}
async fn completed(core: &EngineCore, id: &str, opener: &str) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if read(core, id).iter().any(|entry| entry.turn.as_ref().is_some_and(|mark| {
                mark.opened_by == opener && mark.outcome == TurnOutcome::Completed
            })) { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("the turn completes");
}

#[tokio::test]
async fn a_side_chat_takes_the_newest_successful_turn() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    let mut entries = vec![
        user("u1"), reply("a1", "u1", TurnOutcome::Completed),
        user("u2"), reply("a2", "u2", TurnOutcome::Completed),
        user("u3"), reply("a3", "u3", TurnOutcome::Errored),
        user("u4"), reply("a4", "u4", TurnOutcome::Interrupted),
    ];
    entries[0].context_omitted = Some(42);
    // An older build answered this turn between two marked turns.
    entries[3].turn = None;
    write(&core, "main", &entries);
    create(&core, "side", "main", "side", None).await.unwrap();
    let copied = read(&core, "side");
    let mut expected = entries[..4].to_vec();
    expected[0].context_omitted = None;
    assert_eq!(&copied[..4], expected);
    assert_eq!(copied.len(), 5);
    assert!(matches!(seam(&copied), MessagePart::Fork { fork_kind: Some(ForkKind::Side), through_entry_id: Some(id), .. } if id == "a2"));
    assert_eq!(read(&core, "main"), entries);
    create(&core, "mixed-branch", "main", "branch", Some("a2")).await.unwrap();
    assert_eq!(read(&core, "mixed-branch").len(), 5);
    // A legacy transcript still goes through the same boundary reader.
    source(&core, "legacy");
    write(&core, "legacy", &[user("old-u"), entry("old-a", MessageRole::Assistant)]);
    create(&core, "old-side", "legacy", "side", None).await.unwrap();
    assert_eq!(read(&core, "old-side").len(), 3);
    core.shutdown().await;
}

#[tokio::test]
async fn a_side_chat_of_a_busy_chat_notes_what_it_works_on() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let core = engine(dir.path(), Some(gate.clone()));
    source(&core, "main");
    write(&core, "main", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    let prompt = "é".repeat(8_001);
    core.sessions.dispatch("main", HarnessId::Mock, request(&prompt), Some("u2".into())).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.sessions.running_turn("main").as_deref() != Some("u2") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    core.doc_host.queue_message_with_behavior("main", "queued, not running", vec![], true).unwrap();
    let before = core.doc_host.open("main").unwrap().doc().read_queue().unwrap();
    let source_before = read(&core, "main");
    create(&core, "side", "main", "side", None).await.unwrap();
    let copied = read(&core, "side");
    assert_eq!(copied.len(), 3);
    assert!(matches!(seam(&copied), MessagePart::Fork { running_request: Some(text), .. } if text == &"é".repeat(8_000)));
    create(&core, "branch", "main", "branch", Some("a1")).await.unwrap();
    assert_eq!(core.sessions.running_turn("main").as_deref(), Some("u2"));
    assert_eq!(read(&core, "main"), source_before);
    assert_eq!(core.doc_host.open("main").unwrap().doc().read_queue().unwrap(), before);
    gate.add_permits(1);
    completed(&core, "main", "u2").await;
    core.shutdown().await;
}

#[tokio::test]
async fn a_later_turns_early_opener_is_not_part_of_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    let entries = vec![user("u1"), user("steer"), user("u2"),
        reply("a1", "u1", TurnOutcome::Completed), reply("a2", "u2", TurnOutcome::Errored)];
    write(&core, "main", &entries);
    for (id, mode, through) in [("branch", "branch", Some("a1")), ("side", "side", None)] {
        create(&core, id, "main", mode, through).await.unwrap();
        let copied = read(&core, id);
        assert_eq!(&copied[..3], &[entries[0].clone(), entries[1].clone(), entries[3].clone()]);
        assert_eq!(copied.len(), 4);
    }
    assert_eq!(read(&core, "main"), entries);
    core.shutdown().await;
}

#[tokio::test]
async fn a_continuation_does_not_remove_the_copied_question() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    for (name, outcome) in [("completed", TurnOutcome::Completed),
        ("errored", TurnOutcome::Errored), ("interrupted", TurnOutcome::Interrupted)]
    {
        source(&core, name);
        let entries = vec![user("u1"), reply("a1", "u1", TurnOutcome::Completed),
            reply("a1b", "u1", outcome)];
        write(&core, name, &entries);
        let branch = format!("branch-{name}");
        create(&core, &branch, name, "branch", Some("a1")).await.unwrap();
        assert_eq!(&read(&core, &branch)[..2], &entries[..2]);
        if outcome != TurnOutcome::Completed {
            let side = format!("side-{name}");
            create(&core, &side, name, "side", None).await.unwrap();
            assert_eq!(&read(&core, &side)[..2], &entries[..2]);
        }
    }
    source(&core, "interleaved");
    let entries = vec![user("u1"), reply("a0", "u1", TurnOutcome::Completed),
        user("u2"), user("u3"), reply("a1", "u2", TurnOutcome::Completed),
        reply("a1b", "u1", TurnOutcome::Errored), reply("a3", "u3", TurnOutcome::Errored)];
    write(&core, "interleaved", &entries);
    for (id, mode, through) in [("branch", "branch", Some("a1")), ("side", "side", None)] {
        create(&core, id, "interleaved", mode, through).await.unwrap();
        let copied = read(&core, id);
        assert_eq!(&copied[..4], &[entries[0].clone(), entries[1].clone(), entries[2].clone(), entries[4].clone()]);
        assert_eq!(copied.len(), 5);
    }
    core.shutdown().await;
}

#[tokio::test]
async fn a_running_turns_early_opener_is_not_part_of_the_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let core = engine(dir.path(), Some(gate.clone()));
    source(&core, "main");
    write(&core, "main", &[user("u1"), user("steer")]);
    core.sessions.dispatch("main", HarnessId::Mock, request("next request"), Some("u2".into())).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.sessions.running_turn("main").as_deref() != Some("u2") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    write(&core, "main", &[reply("a1", "u1", TurnOutcome::Completed)]);
    let before = read(&core, "main");
    for (id, mode, through) in [("branch", "branch", Some("a1")), ("side", "side", None)] {
        create(&core, id, "main", mode, through).await.unwrap();
        let copied = read(&core, id);
        assert_eq!(copied.iter().map(|entry| entry.id.as_str()).collect::<Vec<_>>(),
            vec!["u1", "steer", "a1", if mode == "side" { "fork:side" } else { "fork:branch" }]);
        if mode == "side" {
            assert!(matches!(seam(&copied), MessagePart::Fork { running_request: Some(text), .. } if text == "next request"));
        }
    }
    assert_eq!(read(&core, "main"), before);
    gate.add_permits(1);
    completed(&core, "main", "u2").await;
    core.shutdown().await;
}

#[tokio::test]
async fn a_running_continuation_keeps_an_earlier_turns_opener() {
    let dir = tempfile::tempdir().unwrap();
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let core = engine(dir.path(), Some(gate.clone()));
    source(&core, "main");
    write(&core, "main", &[user("u1")]);
    core.sessions.dispatch("main", HarnessId::Mock, request("continue"), Some("u1".into())).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.sessions.running_turn("main").as_deref() != Some("u1") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    write(&core, "main", &[reply("a0", "u1", TurnOutcome::Completed),
        user("u2"), reply("a1", "u2", TurnOutcome::Completed)]);
    let before = read(&core, "main");
    for (id, mode, through) in [("branch", "branch", Some("a1")), ("side", "side", None)] {
        create(&core, id, "main", mode, through).await.unwrap();
        let copied = read(&core, id);
        assert_eq!(&copied[..before.len()], before.as_slice());
        assert_eq!(copied.len(), before.len() + 1);
    }
    assert_eq!(read(&core, "main"), before);
    gate.add_permits(1);
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.sessions.running_turn("main").is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.unwrap();
    core.shutdown().await;
}

#[tokio::test]
async fn a_side_chat_starts_before_any_answer() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    write(&core, "main", &[user("u1")]);
    let chat = create(&core, "side", "main", "side", None).await.unwrap();
    assert_eq!(chat.child_kind, Some(ChildKind::Side));
    let copied = read(&core, "side");
    assert_eq!(copied.len(), 1);
    assert!(matches!(seam(&copied), MessagePart::Fork { through_entry_id: None, running_request: None, .. }));
    let error = rpc(&core, methods::FORK_SIDE_CHAT, json!({"chatId":"old-side", "sourceChatId":"main"})).await.unwrap_err();
    assert!(error.contains("Wait for a completed response"));
    assert!(core.workspace.chat("old-side").unwrap().is_none());
    assert!(!core.doc_host.sync_statuses().iter().any(|(id, _)| id == "old-side"));
    core.shutdown().await;
}

#[tokio::test]
async fn a_side_chat_from_a_side_chat_is_its_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    create(&core, "side", "main", "side", None).await.unwrap();
    write(&core, "side", &[user("side-u"), reply("side-a", "side-u", TurnOutcome::Completed)]);
    let sibling = create(&core, "sibling", "side", "side", None).await.unwrap();
    assert_eq!(sibling.parent_chat_id.as_deref(), Some("main"));
    assert_eq!(sibling.child_kind, Some(ChildKind::Side));
    assert_eq!(&read(&core, "sibling")[..3], read(&core, "side"));
    core.shutdown().await;
}

#[tokio::test]
async fn a_child_thread_has_no_side_chats() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "child");
    let mut child = core.workspace.chat("child").unwrap().unwrap();
    child.parent_chat_id = Some("parent".into());
    child.child_kind = Some(ChildKind::Subagent);
    core.workspace.import_chat_row(&child).unwrap();
    assert!(create(&core, "side", "child", "side", None).await.unwrap_err().contains("A child thread has no side chats"));
    assert!(core.workspace.chat("side").unwrap().is_none());
    assert!(!core.doc_host.sync_statuses().iter().any(|(id, _)| id == "side"));
    core.shutdown().await;
}

#[tokio::test]
async fn a_branch_holds_the_conversation_through_its_answer() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    let mut tail = reply("continuation", "u1", TurnOutcome::Completed);
    tail.continuation_of = Some("a1".into());
    let entries = vec![user("u1"), entry("a1", MessageRole::Assistant), user("steer"), tail, user("later")];
    write(&core, "main", &entries);
    let chat = create(&core, "branch", "main", "branch", Some("a1")).await.unwrap();
    assert_eq!(chat.parent_chat_id, None);
    assert_eq!(chat.child_kind, None);
    assert_eq!(chat.title.as_deref(), Some("Original title"));
    let copied = read(&core, "branch");
    assert_eq!(&copied[..4], &entries[..4]);
    assert_eq!(copied.len(), 5);
    assert!(matches!(seam(&copied), MessagePart::Fork { fork_kind: Some(ForkKind::Branch), through_entry_id: Some(id), .. } if id == "a1"));
    assert_eq!(create(&core, "branch", "main", "branch", Some("a1")).await.unwrap(), chat);
    assert!(create(&core, "raw-branch", "main", "branch", Some("continuation"))
        .await.unwrap_err().contains("Only a completed response can be branched from"));
    assert!(core.workspace.chat("raw-branch").unwrap().is_none());
    core.shutdown().await;
}

#[tokio::test]
async fn only_a_completed_answer_can_be_branched() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    let entries = vec![user("u1"), entry("intermediate", MessageRole::Assistant), user("steer"),
        reply("a1", "u1", TurnOutcome::Completed), user("u2"), reply("a2", "u2", TurnOutcome::Errored),
        user("u3"), reply("a3", "u3", TurnOutcome::Interrupted), user("u4"), entry("unmarked", MessageRole::Assistant)];
    write(&core, "main", &entries);
    for through in ["intermediate", "a2", "a3", "u4", "unmarked", "missing"] {
        assert!(create(&core, "rejected", "main", "branch", Some(through)).await.unwrap_err().contains("Only a completed response can be branched from"));
        assert!(core.workspace.chat("rejected").unwrap().is_none());
        assert!(!core.doc_host.sync_statuses().iter().any(|(id, _)| id == "rejected"));
    }
    assert!(create(&core, "missing-cut", "main", "branch", None).await.is_err());
    assert!(create(&core, "missing-source", "gone", "side", None).await.is_err());
    for target in ["rejected", "missing-cut", "missing-source"] {
        assert!(!core.doc_host.sync_statuses().iter().any(|(id, _)| id == target));
        assert!(!core.doc_host.store().has_snapshot(target).unwrap());
    }
    assert!(create(&core, "", "main", "side", None).await.is_err());
    core.shutdown().await;
}

#[tokio::test]
async fn a_branch_of_a_child_thread_is_a_main_chat() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "child");
    let mut child = core.workspace.chat("child").unwrap().unwrap();
    child.parent_chat_id = Some("parent".into());
    child.child_kind = Some(ChildKind::Subagent);
    core.workspace.import_chat_row(&child).unwrap();
    write(&core, "child", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    let branch = create(&core, "branch", "child", "branch", Some("a1")).await.unwrap();
    assert_eq!(branch.parent_chat_id, None);
    assert_eq!(branch.child_kind, None);
    source(&core, "new-child");
    let mut new_child = core.workspace.chat("new-child").unwrap().unwrap();
    new_child.parent_chat_id = Some("branch".into());
    new_child.child_kind = Some(ChildKind::Subagent);
    core.workspace.import_chat_row(&new_child).unwrap();
    let registered = rpc(&core, methods::REGISTER_DELEGATED_TASK, json!({
        "chatId":"branch", "childChatId":"new-child", "messageId":"task-message", "title":"Work",
    })).await.unwrap();
    assert!(registered["taskId"].is_string());
    core.shutdown().await;
}

#[tokio::test]
async fn the_new_row_carries_only_whats_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "child");
    let mut original = core.workspace.chat("child").unwrap().unwrap();
    original.parent_chat_id = Some("parent".into());
    original.child_kind = Some(ChildKind::Subagent);
    original.harness_session_id = Some("provider".into());
    original.harness_session_cwd = Some("/old".into());
    original.harness_session_harness = Some("mock".into());
    original.archived = true;
    original.last_seen_at = Some(chrono::Utc::now());
    core.workspace.import_chat_row(&original).unwrap();
    core.workspace.set_chat_sleep("child", Some(chrono::Utc::now() + chrono::Duration::hours(1))).unwrap();
    let original = core.workspace.chat("child").unwrap().unwrap();
    assert!(original.sleep.is_some());
    write(&core, "child", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    let chat = create(&core, "branch", "child", "branch", Some("a1")).await.unwrap();
    assert_eq!(chat.device_id, original.device_id);
    assert_eq!(chat.cwd, original.cwd);
    assert_eq!(chat.branch, original.branch);
    assert_eq!(chat.checkout_id, original.checkout_id);
    assert_eq!(chat.space_id, original.space_id);
    assert_eq!(chat.source_context, original.source_context);
    assert_eq!(chat.config, original.config);
    assert_eq!(chat.sleep, None);
    assert_eq!(chat.harness_session_id, None);
    assert_eq!(chat.harness_session_cwd, None);
    assert_eq!(chat.harness_session_harness, None);
    assert_eq!(chat.last_seen_at, None);
    assert_eq!(chat.last_message_at, None);
    assert_eq!(chat.last_message_preview, None);
    assert_eq!(chat.room_gen, Some(2));
    assert!(!chat.archived);
    core.shutdown().await;
}

#[tokio::test]
async fn the_same_id_is_the_same_chat() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    for id in ["main", "other"] {
        source(&core, id);
        write(&core, id, &[user("u1"), reply("a1", "u1", TurnOutcome::Completed), user("u2"), reply("a2", "u2", TurnOutcome::Completed)]);
    }
    let first = create(&core, "branch", "main", "branch", Some("a1")).await.unwrap();
    assert_eq!(first.created_at.timestamp_subsec_nanos() % 1_000_000, 0);
    let before = read(&core, "branch");
    assert_eq!(create(&core, "branch", "main", "branch", Some("a1")).await.unwrap(), first);
    for (from, mode, through) in [("other", "branch", Some("a1")), ("main", "branch", Some("a2")), ("main", "side", None)] {
        assert!(create(&core, "branch", from, mode, through).await.unwrap_err().contains("Chat id already exists"));
        assert_eq!(core.workspace.chat("branch").unwrap().unwrap(), first);
        assert_eq!(read(&core, "branch"), before);
    }
    source(&core, "unrelated");
    assert!(create(&core, "unrelated", "main", "side", None).await.unwrap_err().contains("Chat id already exists"));
    core.shutdown().await;
}

#[tokio::test]
async fn ordinary_target_mutations_cannot_receive_a_failed_fork_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    write(&core, "main", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    for operation in ["create", "claim", "delete"] {
        for attempt in 0..8 {
            let id = format!("racing-{operation}-{attempt}");
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let worker = {
                let workspace = core.workspace.clone();
                let device = core.device_id.clone();
                let id = id.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    match operation {
                        "create" => workspace.create_chat(&id, None, Some(&device), None, Some("/tmp".into())),
                        "claim" => workspace.claim_chat(&id, None),
                        "delete" => workspace.delete_chat(&id).map(drop),
                        _ => unreachable!(),
                    }.unwrap();
                })
            };
            barrier.wait();
            let result = create(&core, &id, "main", "branch", Some("a1")).await;
            worker.join().unwrap();
            if let Err(error) = result {
                assert!(error.contains("Chat id already exists"), "{error}");
                assert!(!core.doc_host.store().has_snapshot(&id).unwrap(), "{operation} received a fork snapshot");
                assert!(!core.doc_host.store().has_pending_chat_updates(&id).unwrap());
                assert!(read(&core, &id).is_empty(), "{operation} received fork entries");
            } else {
                assert_eq!(read(&core, &id).len(), 3);
            }
        }
    }
    core.shutdown().await;
}

#[tokio::test]
async fn an_unresolved_claim_cannot_choose_a_side_parent_even_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = engine(dir.path(), None);
    core.workspace.claim_chat("pending", Some("/tmp")).unwrap();
    write(&core, "pending", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    for reopened in [false, true] {
        if reopened {
            core.shutdown().await;
            drop(core);
            core = engine(dir.path(), None);
        }
        assert!(core.workspace.parent_unknown("pending"));
        let error = create(&core, "side", "pending", "side", None).await.unwrap_err();
        assert!(error.contains("still syncing"), "{error}");
        let error = rpc(&core, methods::FORK_SIDE_CHAT,
            json!({"chatId":"wrapped", "sourceChatId":"pending"})).await.unwrap_err();
        assert!(error.contains("still syncing"), "{error}");
        for id in ["side", "wrapped"] {
            assert!(core.workspace.chat(id).unwrap().is_none());
            assert!(!core.doc_host.store().has_snapshot(id).unwrap());
            assert!(!core.doc_host.store().has_pending_chat_updates(id).unwrap());
        }
    }
    // The real create can reveal that the source is itself a side chat.
    let mut pending = core.workspace.chat("pending").unwrap().unwrap();
    pending.parent_chat_id = Some("actual-root".into());
    pending.child_kind = Some(ChildKind::Side);
    core.workspace.import_chat_row(&pending).unwrap();
    assert!(!core.workspace.parent_unknown("pending"));
    let side = create(&core, "side", "pending", "side", None).await.unwrap();
    assert_eq!(side.parent_chat_id.as_deref(), Some("actual-root"));
    core.shutdown().await;
}

#[tokio::test]
async fn a_retry_cannot_revive_a_deleted_target() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    write(&core, "main", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    for id in ["purged", "retained"] {
        create(&core, id, "main", "branch", Some("a1")).await.unwrap();
        if id == "purged" {
            core.sessions.dispatch(id, HarnessId::Mock, request("Continue"), Some("new-u".into())).await.unwrap();
            completed(&core, id, "new-u").await;
            let mut cached = core.sessions.session_status(id).unwrap();
            cached.chat_id = "session-only".into();
            core.workspace.record_session(&cached);
            assert!(create(&core, "session-only", "main", "branch", Some("a1")).await.is_err());
            assert!(core.workspace.chat("session-only").unwrap().is_none());
            rpc(&core, methods::MUTATE, json!({"op":"deleteChat", "chatId":id})).await.unwrap();
        } else {
            core.workspace.delete_chat(id).unwrap();
        }
        assert!(core.workspace.chat_deleted(id));
        assert!(create(&core, id, "main", "branch", Some("a1")).await.is_err());
        assert!(core.workspace.chat_deleted(id));
        assert!(core.workspace.chat(id).unwrap().is_none());
    }
    assert!(!core.doc_host.sync_statuses().iter().any(|(id, _)| id == "purged"));
    core.shutdown().await;
    drop(core);
    let reopened = engine(dir.path(), None);
    for id in ["purged", "retained"] {
        assert!(create(&reopened, id, "main", "branch", Some("a1")).await.is_err());
        assert!(reopened.workspace.chat_deleted(id));
    }
    reopened.shutdown().await;
}

#[tokio::test]
async fn retries_do_not_require_the_source_to_still_be_on_this_device() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    write(&core, "main", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    let branch = create(&core, "branch", "main", "branch", Some("a1")).await.unwrap();
    let side = create(&core, "side", "main", "side", None).await.unwrap();
    let wrapped = rpc(&core, methods::FORK_SIDE_CHAT,
        json!({"chatId":"wrapped", "sourceChatId":"main", "parentChatId":"chosen-parent"})).await.unwrap();
    let mut moved = core.workspace.chat("main").unwrap().unwrap();
    moved.device_id = "another-device".into();
    core.workspace.import_chat_row(&moved).unwrap();
    for deleted in [false, true] {
        if deleted {
            core.workspace.delete_chat("main").unwrap();
        }
        assert_eq!(create(&core, "branch", "main", "branch", Some("a1")).await.unwrap(), branch);
        assert_eq!(create(&core, "side", "main", "side", None).await.unwrap(), side);
        assert_eq!(rpc(&core, methods::FORK_SIDE_CHAT,
            json!({"chatId":"wrapped", "sourceChatId":"main", "parentChatId":"chosen-parent"})).await.unwrap(), wrapped);
        for (id, mode, through) in [("branch", "branch", Some("different")), ("side", "branch", Some("a1"))] {
            assert!(create(&core, id, "main", mode, through).await.unwrap_err().contains("Chat id already exists"));
        }
        assert!(rpc(&core, methods::FORK_SIDE_CHAT,
            json!({"chatId":"wrapped", "sourceChatId":"main", "parentChatId":"different"})).await.unwrap_err().contains("Chat id already exists"));
    }
    core.shutdown().await;
}

#[tokio::test]
async fn a_create_cut_off_before_its_row_finishes_on_retry() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    let mut entries = vec![user("u1"), reply("a1", "u1", TurnOutcome::Completed)];
    write(&core, "main", &entries);
    let mut marker = entry("fork:branch", MessageRole::System);
    marker.parts = vec![MessagePart::Fork {
        id: "fork:branch".into(), source_chat_id: "main".into(), source_title: "Original title".into(),
        fork_kind: Some(ForkKind::Branch), through_entry_id: Some("a1".into()), running_request: None,
    }];
    entries.push(marker);
    write(&core, "branch", &entries);
    for id in ["branch", "main"] {
        let bytes = core.doc_host.open(id).unwrap().doc().export_snapshot().unwrap();
        core.doc_host.store().save_snapshot(id, &bytes).unwrap();
    }
    assert!(core.workspace.chat("branch").unwrap().is_none());
    core.shutdown().await;
    drop(core);
    let reopened = engine(dir.path(), None);
    let branch = create(&reopened, "branch", "main", "branch", Some("a1")).await.unwrap();
    assert_eq!(branch.parent_chat_id, None);
    assert_eq!(read(&reopened, "branch"), entries);
    assert_eq!(create(&reopened, "branch", "main", "branch", Some("a1")).await.unwrap(), branch);
    reopened.shutdown().await;
}

#[tokio::test]
async fn a_branch_outlives_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let core = engine(dir.path(), None);
    source(&core, "main");
    write(&core, "main", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    let branch = create(&core, "branch", "main", "branch", Some("a1")).await.unwrap();
    let before = read(&core, "branch");
    rpc(&core, methods::MUTATE, json!({"op":"deleteChat", "chatId":"main"})).await.unwrap();
    assert_eq!(create(&core, "branch", "main", "branch", Some("a1")).await.unwrap(), branch);
    assert!(create(&core, "branch", "main", "branch", Some("other")).await.unwrap_err().contains("Chat id already exists"));
    assert!(core.workspace.chat("main").unwrap().is_none());
    assert_eq!(read(&core, "branch"), before);
    core.sessions.dispatch("branch", HarnessId::Mock, request("Continue here"), Some("new-u".into())).await.unwrap();
    completed(&core, "branch", "new-u").await;
    assert_eq!(&read(&core, "branch")[..before.len()], before);
    assert!(core.workspace.chat("main").unwrap().is_none());
    core.shutdown().await;
}

#[tokio::test]
async fn a_branch_is_renamed_by_its_first_message() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = |cwd: &std::path::Path, args: &[&str]| {
        let output = std::process::Command::new("git").args(args).current_dir(cwd).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&repo, &["init"]);
    git(&repo, &["-c", "user.name=History Test", "-c", "user.email=history@example.invalid",
        "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-m", "Initial"]);
    let worktree = dir.path().join("shared-worktree");
    git(&repo, &["worktree", "add", "-b", "zeron/shared-worktree", worktree.to_str().unwrap()]);
    let core = engine(&dir.path().join("data"), None);
    source(&core, "main");
    let mut original = core.workspace.chat("main").unwrap().unwrap();
    original.cwd = Some(worktree.to_string_lossy().into_owned());
    original.branch = Some("zeron/shared-worktree".into());
    core.workspace.import_chat_row(&original).unwrap();
    let original = core.workspace.chat("main").unwrap().unwrap();
    write(&core, "main", &[user("u1"), reply("a1", "u1", TurnOutcome::Completed)]);
    for id in ["auto", "manual"] {
        create(&core, id, "main", "branch", Some("a1")).await.unwrap();
    }
    create(&core, "side", "main", "side", None).await.unwrap();
    create(&core, "archived-side", "main", "side", None).await.unwrap();
    core.workspace.set_chat_archived("archived-side", true).unwrap();
    core.workspace.rename_chat("manual", "My chosen name").unwrap();
    for id in ["auto", "manual", "side"] {
        let mut run = request("Investigate this new direction");
        run.cwd = worktree.to_string_lossy().into_owned();
        core.sessions.dispatch(id, HarnessId::Mock, run, Some(format!("{id}-u"))).await.unwrap();
        completed(&core, id, &format!("{id}-u")).await;
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if core.workspace.chat("auto").unwrap().unwrap().title.as_deref() == Some("Investigate this new direction") { break; }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("the temporary branch title is replaced");
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.workspace.chat("side").unwrap().unwrap().title.as_deref() != Some("Investigate this new direction") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("the side chat is titled without renaming the shared branch");
    assert_eq!(core.workspace.chat("manual").unwrap().unwrap().title.as_deref(), Some("My chosen name"));
    assert_eq!(git(&worktree, &["branch", "--show-current"]), "zeron/shared-worktree");
    assert_eq!(core.workspace.chat("main").unwrap().unwrap(), original);
    assert_eq!(core.workspace.chat("auto").unwrap().unwrap().branch, original.branch);
    for id in ["auto", "manual", "side"] {
        core.workspace.delete_chat(id).unwrap();
    }
    core.workspace.rename_chat("main", "").unwrap();
    let mut run = request("Name the source later");
    run.cwd = worktree.to_string_lossy().into_owned();
    core.sessions.dispatch("main", HarnessId::Mock, run, Some("main-u".into())).await.unwrap();
    completed(&core, "main", "main-u").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.workspace.chat("main").unwrap().unwrap().title.as_deref() != Some("Name the source later") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("the source is titled while only an archived side chat shares its cwd");
    assert_eq!(git(&worktree, &["branch", "--show-current"]), "zeron/shared-worktree");
    let isolated = dir.path().join("child-worktree");
    git(&repo, &["worktree", "add", "-b", "zeron/child-worktree", isolated.to_str().unwrap()]);
    source(&core, "isolated-child");
    let mut child = core.workspace.chat("isolated-child").unwrap().unwrap();
    child.title = None;
    child.parent_chat_id = Some("main".into());
    child.child_kind = Some(ChildKind::Subagent);
    child.cwd = Some(isolated.to_string_lossy().into_owned());
    child.branch = Some("zeron/child-worktree".into());
    core.workspace.import_chat_row(&child).unwrap();
    let mut run = request("Name isolated child");
    run.cwd = isolated.to_string_lossy().into_owned();
    core.sessions.dispatch("isolated-child", HarnessId::Mock, run, Some("child-u".into())).await.unwrap();
    completed(&core, "isolated-child", "child-u").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while core.workspace.chat("isolated-child").unwrap().unwrap().title.as_deref() != Some("Name isolated child") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("a child with its own worktree is titled");
    assert_eq!(git(&isolated, &["branch", "--show-current"]), "zeron/name-isolated-child");
    core.shutdown().await;
}
