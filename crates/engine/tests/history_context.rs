use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use std::sync::{Arc, Mutex};
use zeron_doc::{MessagePart, MessageRole, MessageStatus, SessionMessageEntry};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, ChildKind, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SteeringMode,
};

struct Capture {
    id: HarnessId,
    requests: Arc<Mutex<Vec<RunRequest>>>,
}
#[async_trait]
impl Harness for Capture {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        "Capture"
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        _: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let cwd = request.cwd.clone();
        self.requests.lock().unwrap().push(request);
        let session = format!("{}-session", self.id.as_str());
        Ok(futures::stream::iter(vec![
            Ok(AgentEvent::SessionStarted {
                harness: self.id,
                model: "capture".into(),
                tools: vec![],
                cwd,
                session_id: session.clone(),
                assistant_message_id: uuid::Uuid::new_v4().to_string(),
            }),
            Ok(AgentEvent::TextDelta {
                text: "Side answer".into(),
            }),
            Ok(AgentEvent::Done {
                status: DoneStatus::Completed,
                result: None,
                error: None,
                session_id: Some(session),
            }),
        ])
        .boxed())
    }
}
fn message(id: &str, role: MessageRole, text: &str, status: MessageStatus) -> SessionMessageEntry {
    SessionMessageEntry {
        duration_ms: None,
        turn: None,
        context_omitted: None,
        id: id.into(),
        role,
        parts: vec![MessagePart::Text {
            id: format!("{id}-text"),
            text: text.into(),
        }],
        created_at: 1,
        device_id: "device".into(),
        status: Some(status),
        continuation_of: None,
    }
}

async fn captured_turn(
    core: &EngineCore,
    requests: &Arc<Mutex<Vec<RunRequest>>>,
    chat: &str,
    harness: HarnessId,
    prompt: &str,
    message_id: &str,
) -> RunRequest {
    let before = requests.lock().unwrap().len();
    let resume = core
        .workspace
        .chat(chat)
        .unwrap()
        .unwrap()
        .harness_session_id;
    core.sessions
        .dispatch(
            chat,
            harness,
            RunRequest {
                mcp: None,
                prompt: prompt.into(),
                harness: Some(harness),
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
                resume,
                attachments: vec![],
                worktree: None,
                env: Default::default(),
                extra_mcp: Vec::new(),
                system_instructions: None,
                disable_native_subagents: false,
            },
            Some(message_id.into()),
        )
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while requests.lock().unwrap().len() == before
            || core
                .sessions
                .session_status(chat)
                .is_some_and(|s| s.status != zeron_proto::SessionStatus::Idle)
        {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    requests.lock().unwrap()[before].clone()
}

struct Rig {
    core: EngineCore,
    requests: Arc<Mutex<Vec<RunRequest>>>,
    _dir: tempfile::TempDir,
}

fn rig(parent: Option<ChildKind>) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let registry = HarnessRegistry::new();
    for id in [HarnessId::Mock, HarnessId::Codex] {
        registry.register(Arc::new(Capture {
            id,
            requests: requests.clone(),
        }));
    }
    let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None).unwrap();
    core.workspace
        .create_chat("main", None, Some(&core.device_id), None, Some("/tmp".into()))
        .unwrap();
    core.workspace
        .create_chat_hosted(
            "target",
            None,
            Some(&core.device_id),
            None,
            None,
            Some("/tmp".into()),
            parent.map(|_| "main".into()),
            parent,
        )
        .unwrap();
    Rig {
        core,
        requests,
        _dir: dir,
    }
}

impl Rig {
    fn push(&self, id: &str, role: MessageRole, text: &str) {
        self.core.doc_host.open("target").unwrap().doc()
            .push_message(&message(id, role, text, MessageStatus::Complete))
            .unwrap();
    }

    fn history(&self) {
        self.push("u-first", MessageRole::User, "Remember PINEAPPLE");
        self.push("a-first", MessageRole::Assistant, "I remember PINEAPPLE");
    }

    fn seam(&self, kind: Option<zeron_doc::ForkKind>, running: Option<&str>) {
        self.core.doc_host.open("target").unwrap().doc()
            .push_message(&SessionMessageEntry {
                parts: vec![MessagePart::Fork {
                    id: "fork-target".into(),
                    source_chat_id: "main".into(),
                    source_title: "Main\nconversation".into(),
                    fork_kind: kind,
                    through_entry_id: None,
                    running_request: running.map(str::to_owned),
                }],
                ..message("seam", MessageRole::System, "", MessageStatus::Complete)
            })
            .unwrap();
    }

    async fn turn(&self, harness: HarnessId, prompt: &str, id: &str) -> RunRequest {
        captured_turn(&self.core, &self.requests, "target", harness, prompt, id).await
    }

    fn entries(&self) -> Vec<SessionMessageEntry> {
        self.core.doc_host.open("target").unwrap().doc()
            .read_entries().unwrap()
    }
}

fn transcript(prompt: &str) -> Vec<serde_json::Value> {
    serde_json::from_str(
        prompt.split("<conversation>\n").nth(1).unwrap()
            .split("\n</conversation>").next().unwrap(),
    ).unwrap()
}

#[tokio::test]
async fn a_branch_without_a_parent_carries_its_history_once() {
    let rig = rig(None);
    rig.history();
    rig.seam(Some(zeron_doc::ForkKind::Branch), None);
    let first = rig.turn(HarnessId::Mock, "Continue", "u1").await;
    assert!(first.prompt.starts_with("You are continuing a conversation branched from \"Main conversation\"."));
    assert!(first.prompt.contains("PINEAPPLE"));
    assert!(first.prompt.ends_with("Continue"));
    assert!(rig.entries().iter().all(|entry| entry.context_omitted.is_none()));
    let next = rig.turn(HarnessId::Mock, "Next", "u2").await;
    assert_eq!(next.prompt, "Next");
    assert_eq!(next.resume.as_deref(), Some("mock-session"));
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_side_chat_is_told_to_answer_only() {
    for kind in [None, Some(zeron_doc::ForkKind::Side)] {
        let rig = rig(Some(ChildKind::Side));
        rig.history();
        rig.seam(kind, None);
        let received = rig.turn(HarnessId::Mock, "Why?", "u1").await;
        assert!(received.prompt.starts_with("You are in a side chat next to the main conversation \"Main conversation\", which may still be running in the same folder."));
        assert!(received.prompt.contains("Use the conversation below as background. Answer the person's question here; do not continue or redo the main task unless they ask you to change something."));
        assert!(received.prompt.contains("PINEAPPLE"));
        assert!(received.prompt.ends_with("Why?"));
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn a_side_chat_hears_what_the_main_chat_is_doing() {
    let rig = rig(Some(ChildKind::Side));
    rig.history();
    rig.seam(
        Some(zeron_doc::ForkKind::Side),
        Some("Implement the unfinished feature"),
    );
    let received = rig.turn(HarnessId::Mock, "Explain", "u1").await;
    assert!(received.prompt.contains("The main conversation is currently working on: Implement the unfinished feature"));
    assert!(!transcript(&received.prompt).iter().any(|message| {
        message["text"].as_str().unwrap().contains("unfinished feature")
    }));
    rig.core.shutdown().await;
}

#[tokio::test]
async fn an_empty_side_chat_carries_its_intro_once() {
    let rig = rig(Some(ChildKind::Side));
    rig.seam(Some(zeron_doc::ForkKind::Side), Some("Still working"));
    let received = rig.turn(HarnessId::Mock, "Explain", "u1").await;
    assert!(received.prompt.starts_with("You are in a side chat"));
    assert!(!received.prompt.contains("Use the conversation below as background."));
    assert!(!received.prompt.contains("<conversation>"));
    assert!(received.prompt.contains("The main conversation is currently working on: Still working"));
    assert!(received.prompt.ends_with("Explain"));
    assert_eq!(
        rig.core.doc_host.open("target").unwrap().doc()
            .fork_history_session().as_deref(),
        Some("mock-session"),
    );
    assert_eq!(
        rig.turn(HarnessId::Mock, "Next", "u2").await.prompt,
        "Next",
    );
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_blank_side_chat_and_a_child_thread_get_their_prompt_as_is() {
    for kind in [ChildKind::Side, ChildKind::Subagent] {
        let rig = rig(Some(kind));
        assert_eq!(
            rig.turn(HarnessId::Mock, "Original prompt", "u1").await.prompt,
            "Original prompt",
        );
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn a_child_thread_starting_over_is_told_it_was_restored() {
    let rig = rig(Some(ChildKind::Subagent));
    rig.history();
    let received = rig.turn(HarnessId::Mock, "Continue", "u1").await;
    assert!(received.prompt.starts_with("Your previous session could not be restored"));
    assert!(!received.prompt.contains("side chat"));
    assert!(received.prompt.contains("PINEAPPLE"));
    assert!(received.prompt.ends_with("Continue"));
    rig.core.shutdown().await;
}

#[tokio::test]
async fn left_out_messages_are_counted_on_the_message() {
    let rig = rig(None);
    for ix in 0..200 {
        rig.push(
            &format!("old-{ix}"),
            if ix % 2 == 0 { MessageRole::User } else { MessageRole::Assistant },
            &format!("msg-{ix} {}", "x".repeat(7_000)),
        );
    }
    rig.seam(Some(zeron_doc::ForkKind::Branch), None);
    let received = rig.turn(HarnessId::Mock, "Summarize", "final").await;
    let history = transcript(&received.prompt);
    assert_eq!(history.len(), 11);
    assert!(history.first().unwrap()["text"].as_str().unwrap().starts_with("msg-0 "));
    assert!(history.last().unwrap()["text"].as_str().unwrap().starts_with("msg-199 "));
    let omitted = 200 - history.len();
    assert!(received.prompt.contains(&format!("({omitted} messages between the first request")));
    assert!(received.prompt.contains("read_chat tool, chat id target"));
    assert!(received.prompt.len() < 81_000);
    let entries = rig.entries();
    assert_eq!(
        entries.iter().find(|entry| entry.id == "final").unwrap().context_omitted,
        Some(omitted as u32),
    );
    assert_eq!(
        entries.iter().filter(|entry| entry.context_omitted.is_some()).count(),
        1,
    );
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_slash_command_first_leaves_the_history_for_the_next_message() {
    for switched in [false, true] {
        let rig = rig(None);
        let harness = if switched {
            rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
            HarnessId::Codex
        } else {
            rig.history();
            rig.seam(Some(zeron_doc::ForkKind::Branch), None);
            HarnessId::Mock
        };
        assert_eq!(rig.turn(harness, "/review", "slash").await.prompt, "/review");
        let doc = rig.core.doc_host.open("target").unwrap();
        assert_eq!(doc.doc().fork_history_session(), None);
        if switched {
            assert_eq!(
                doc.doc().provider_session(harness.as_str()).unwrap().seen,
                None,
            );
        }
        let received = rig.turn(harness, "What did I ask?", "normal").await;
        assert!(received.prompt.contains("PINEAPPLE"));
        assert!(received.prompt.ends_with("What did I ask?"));
        assert_eq!(rig.turn(harness, "Next", "next").await.prompt, "Next");
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn a_returning_provider_keeps_its_old_watermark_after_a_slash_command() {
    let rig = rig(None);
    rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
    rig.turn(HarnessId::Codex, "Remember MANGO", "missed").await;
    let doc = rig.core.doc_host.open("target").unwrap();
    let seen = doc.doc().provider_session(HarnessId::Mock.as_str()).unwrap().seen;
    assert!(seen.is_some());
    assert_eq!(
        rig.turn(HarnessId::Mock, "/review", "slash").await.prompt,
        "/review",
    );
    assert_eq!(
        doc.doc().provider_session(HarnessId::Mock.as_str()).unwrap().seen,
        seen,
    );
    let received = rig.turn(HarnessId::Mock, "What did I miss?", "normal").await;
    assert!(received.prompt.starts_with("While you were away"));
    assert!(received.prompt.contains("MANGO"));
    assert!(!received.prompt.contains("PINEAPPLE"));
    assert_eq!(rig.turn(HarnessId::Mock, "Next", "next").await.prompt, "Next");
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_side_chat_stays_a_side_chat_when_switching_provider() {
    let rig = rig(Some(ChildKind::Side));
    rig.history();
    rig.seam(Some(zeron_doc::ForkKind::Side), Some("Main work"));
    rig.turn(HarnessId::Mock, "Explain", "u1").await;
    let switched = rig.turn(HarnessId::Codex, "Different view?", "u2").await;
    assert!(switched.prompt.starts_with("This conversation was started with a different AI provider"));
    let returned = rig.turn(HarnessId::Mock, "What did I miss?", "u3").await;
    assert!(returned.prompt.starts_with("While you were away"));
    for prompt in [&switched.prompt, &returned.prompt] {
        assert!(prompt.contains("This is a side chat next to the main conversation \"Main conversation\": answer the person's question here; do not continue or redo the main task unless they ask you to change something."));
        assert!(prompt.contains("The main conversation is currently working on: Main work"));
    }
    rig.core.shutdown().await;
}

#[tokio::test]
async fn a_side_chat_switching_provider_carries_history_only_once() {
    let rig = rig(Some(ChildKind::Side));
    rig.history();
    rig.seam(Some(zeron_doc::ForkKind::Side), None);
    rig.turn(HarnessId::Mock, "Explain", "u1").await;
    let switched = rig.turn(HarnessId::Codex, "Different view?", "u2").await;
    assert!(switched.prompt.contains("PINEAPPLE"));
    assert!(switched.prompt.contains("This is a side chat next to the main conversation"));
    let next = rig.turn(HarnessId::Codex, "Next question", "u3").await;
    assert_eq!(next.resume.as_deref(), Some("codex-session"));
    assert_eq!(next.prompt, "Next question");
    rig.core.shutdown().await;
}
