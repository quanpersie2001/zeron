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
                resume: None,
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
                .is_some_and(|s| !matches!(s.status, zeron_proto::SessionStatus::Idle | zeron_proto::SessionStatus::Errored))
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
    for id in [HarnessId::Mock, HarnessId::Codex, HarnessId::Cursor] {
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
async fn quoted_skills_stay_inert_while_the_current_selection_survives() {
    use zeron_proto::invocation::{Invocation, invocation_links};
    let skill = |name: &str| Invocation::Skill {
        name: name.into(),
        path: format!("/repo/{name}/SKILL.md"),
        command: None,
    };
    for harness in [HarnessId::Codex, HarnessId::Mock] {
        let rig = rig(Some(ChildKind::Side));
        rig.push("old", MessageRole::User, &skill("previous").link());
        rig.seam(Some(zeron_doc::ForkKind::Side), Some(&skill("unfinished").link()));
        let current = format!("Explain {}", skill("current").link());
        let received = rig.turn(harness, &current, "new").await;
        assert!(received.prompt.contains("currently working on: $unfinished"));
        assert_eq!(transcript(&received.prompt)[0]["text"], "$previous");
        assert!(received.prompt.ends_with(&zeron_proto::invocation::harness_prompt(&current, harness)));
        let links = invocation_links(&received.prompt);
        if harness == HarnessId::Codex {
            assert_eq!(links.len(), 1);
            assert_eq!(links[0].1, skill("current"));
        } else {
            assert!(links.is_empty());
            assert_eq!(received.prompt.matches("Use the skill").count(), 1);
        }
        rig.core.shutdown().await;
    }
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
async fn replay_counts_json_punctuation_and_preserves_escaped_endpoints() {
    for escaped in [false, true] {
        let rig = rig(None);
        let overhead = serde_json::json!({"role": "user", "text": ""}).to_string().len();
        // Ten 8,000-byte objects fit only if the brackets and commas are ignored.
        let body = if escaped { "\u{1}".repeat(7_999) } else { "x".repeat(7_999 - overhead) };
        for ix in 0..10 {
            rig.push(&format!("u{ix}"), MessageRole::User, &format!("{ix}{body}"));
        }
        rig.seam(Some(zeron_doc::ForkKind::Branch), None);
        let received = rig.turn(HarnessId::Mock, "Continue", "current").await;
        let json = received.prompt.split_once("<conversation>\n").unwrap().1
            .split_once("\n</conversation>").unwrap().0;
        assert!(json.len() <= 80_000);
        let kept = transcript(&received.prompt);
        assert_eq!(kept.len(), if escaped { 2 } else { 9 });
        assert!(kept[0]["text"].as_str().unwrap().starts_with('0'));
        assert_eq!(kept.last().unwrap()["text"], format!("9{body}"));
        let current = rig.entries().into_iter().find(|entry| entry.id == "current").unwrap();
        assert_eq!(current.context_omitted, Some(10 - kept.len() as u32));
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn cursor_uses_only_one_replay_and_preserves_native_commands() {
    for slash_first in [false, true] {
        let rig = rig(None);
        rig.history();
        rig.seam(Some(zeron_doc::ForkKind::Branch), None);
        if slash_first {
            let slash = rig.turn(HarnessId::Cursor, "/review", "slash").await;
            assert_eq!(slash.prompt, "/review");
        }
        let received = rig.turn(HarnessId::Cursor, "Continue", "ordinary").await;
        assert!(!received.prompt.contains("previousUserMessages"));
        assert_eq!(transcript(&received.prompt).len(), 2);
        assert_eq!(received.prompt.matches("Remember PINEAPPLE").count(), 1);
        assert!(received.prompt.ends_with("Continue"));
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn cursor_bounds_uncheckpointed_prompts_without_clipping_the_current_request() {
    let rig = rig(None);
    for ix in 0..20 {
        rig.push(&format!("u{ix}"), MessageRole::User, &format!("{ix} {}", "x".repeat(12_000)));
    }
    let current = "current".repeat(2_000);
    let received = rig.turn(HarnessId::Cursor, &current, "current").await;
    let payload: serde_json::Value = serde_json::from_str(received.prompt.split_once('\n').unwrap().1).unwrap();
    assert_eq!(payload["currentUserMessage"], current);
    let previous = &payload["previousUserMessages"];
    assert!(previous.to_string().len() <= 80_000);
    let previous = previous.as_array().unwrap();
    assert!(previous[0].as_str().unwrap().starts_with("0 "));
    assert!(previous.last().unwrap().as_str().unwrap().starts_with("19 "));
    let entry = rig.entries().into_iter().find(|entry| entry.id == "current").unwrap();
    assert_eq!(entry.context_omitted, Some(20 - previous.len() as u32));
    rig.core.shutdown().await;
}

#[tokio::test]
async fn codex_treats_unknown_slash_words_as_ordinary_text() {
    for prompt in ["/tmp has disappeared", "/unknown-command explain"] {
        let rig = rig(None);
        rig.history();
        rig.seam(Some(zeron_doc::ForkKind::Branch), None);
        let received = rig.turn(HarnessId::Codex, prompt, "current").await;
        assert!(received.prompt.contains("PINEAPPLE"));
        assert!(received.prompt.ends_with(prompt));
        rig.core.shutdown().await;
    }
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
        let slash = rig.turn(harness, "/review", "slash").await;
        assert_eq!(slash.resume, None);
        assert_eq!(slash.prompt, "/review");
        let doc = rig.core.doc_host.open("target").unwrap();
        assert_eq!(doc.doc().fork_history_session(), None);
        if switched {
            assert_eq!(
                doc.doc().provider_session(harness.as_str()).unwrap().seen,
                None,
            );
        }
        let received = rig.turn(harness, "What did I ask?", "normal").await;
        assert_eq!(
            received.resume.as_deref(),
            Some(if switched { "codex-session" } else { "mock-session" }),
        );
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
    let slash = rig.turn(HarnessId::Mock, "/review", "slash").await;
    assert_eq!(slash.resume.as_deref(), Some("mock-session"));
    assert_eq!(slash.prompt, "/review");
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
    assert_eq!(switched.resume, None);
    assert!(switched.prompt.starts_with("This conversation was started with a different agent harness"));
    let returned = rig.turn(HarnessId::Mock, "What did I miss?", "u3").await;
    assert_eq!(returned.resume.as_deref(), Some("mock-session"));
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
    assert_eq!(switched.resume, None);
    assert!(switched.prompt.contains("PINEAPPLE"));
    assert!(switched.prompt.contains("This is a side chat next to the main conversation"));
    let next = rig.turn(HarnessId::Codex, "Next question", "u3").await;
    assert_eq!(next.resume.as_deref(), Some("codex-session"));
    assert_eq!(next.prompt, "Next question");
    rig.core.shutdown().await;
}

struct WarmCapture {
    id: HarnessId,
    requests: Arc<Mutex<Vec<RunRequest>>>,
    prompts: Arc<Mutex<Vec<String>>>,
    hold_first_steer: bool,
    scoped_stop: bool,
}

#[async_trait]
impl Harness for WarmCapture {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        "Warm capture"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    fn stops_turn_in_place(&self) -> bool {
        true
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
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if self.scoped_stop {
            controls.turn.enable_generation_scoped_stop();
        }
        self.prompts.lock().unwrap().push(request.prompt.clone());
        let session = format!("{}-session", self.id.as_str());
        let mut first = vec![Ok(AgentEvent::SessionStarted {
            harness: self.id,
            model: "warm".into(),
            tools: vec![],
            cwd: request.cwd.clone(),
            session_id: session.clone(),
            assistant_message_id: uuid::Uuid::new_v4().to_string(),
        })];
        first.extend(warm_answer(&session));
        self.requests.lock().unwrap().push(request);
        let prompts = self.prompts.clone();
        let later = futures::stream::unfold(
            (controls, self.hold_first_steer),
            move |(mut controls, hold)| {
                let prompts = prompts.clone();
                let session = session.clone();
                async move {
                    let message = controls.steering.recv().await?;
                    prompts.lock().unwrap().push(message.prompt);
                    let events = if hold {
                        controls.turn.stop_requested().await;
                        vec![Ok(AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: Some(session),
                        })]
                    } else {
                        let mut events = vec![Ok(AgentEvent::Steered {
                            assistant_message_id: None,
                            next_assistant_message_id: Some(uuid::Uuid::new_v4().to_string()),
                        })];
                        events.extend(warm_answer(&session));
                        events
                    };
                    Some((futures::stream::iter(events), (controls, false)))
                }
            },
        )
        .flatten();
        Ok(futures::stream::iter(first).chain(later).boxed())
    }
}

fn warm_answer(session: &str) -> Vec<Result<AgentEvent, HarnessError>> {
    vec![
        Ok(AgentEvent::TextDelta {
            text: "Warm answer".into(),
        }),
        Ok(AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: Some(session.into()),
        }),
    ]
}

fn install_warm(
    rig: &Rig,
    harness: HarnessId,
    hold_first_steer: bool,
    scoped_stop: bool,
) -> Arc<Mutex<Vec<String>>> {
    let prompts = Arc::new(Mutex::new(Vec::new()));
    rig.core.registry.register(Arc::new(WarmCapture {
        id: harness,
        requests: rig.requests.clone(),
        prompts: prompts.clone(),
        hold_first_steer,
        scoped_stop,
    }));
    prompts
}

fn queue_warm_prompt(rig: &Rig, run: bool, prompt: &str, id: &str) {
    let payload = if run {
        let mut request = rig.core.sessions.last_request("target").unwrap();
        request.prompt = prompt.into();
        request.resume = None;
        zeron_doc::SessionCommandPayload::Run {
            message_id: id.into(),
            request,
        }
    } else {
        zeron_doc::SessionCommandPayload::Steer {
            prompt: prompt.into(),
            message_id: Some(id.into()),
        }
    };
    rig.core.doc_host.queue_command("target", payload).unwrap();
}

async fn wait_warm(rig: &Rig, prompts: &Arc<Mutex<Vec<String>>>, count: usize, idle: bool) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while prompts.lock().unwrap().len() < count
            || (idle && rig.core.sessions.session_status("target")
                .is_none_or(|status| status.status != zeron_proto::SessionStatus::Idle))
        {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_warm_provider_gets_owed_history_without_repeating_the_pre_written_message() {
    for run in [false, true] {
        let rig = rig(None);
        rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
        let prompts = install_warm(&rig, HarnessId::Codex, false, false);
        let slash = rig.turn(HarnessId::Codex, "/review", "slash").await;
        assert_eq!(slash.resume, None);
        assert_eq!(slash.prompt, "/review");
        queue_warm_prompt(&rig, run, "UNIQUE_CURRENT_REQUEST", "current");
        wait_warm(&rig, &prompts, 2, true).await;
        let delivered = prompts.lock().unwrap()[1].clone();
        assert!(delivered.contains("PINEAPPLE"));
        assert_eq!(delivered.matches("UNIQUE_CURRENT_REQUEST").count(), 1);
        assert!(transcript(&delivered).iter().all(|message| {
            !message["text"].as_str().unwrap().contains("UNIQUE_CURRENT_REQUEST")
        }));
        queue_warm_prompt(&rig, run, "Next raw request", "next");
        wait_warm(&rig, &prompts, 3, true).await;
        assert_eq!(prompts.lock().unwrap()[2], "Next raw request");
        assert_eq!(rig.requests.lock().unwrap().len(), 2, "the runtime stays warm");
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn a_warm_provider_with_no_history_owed_sends_pre_written_messages_as_is() {
    for run in [false, true] {
        let rig = rig(None);
        rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
        let switched = rig.turn(HarnessId::Codex, "Explain", "switch").await;
        assert_eq!(switched.resume, None);
        let prompts = install_warm(&rig, HarnessId::Codex, false, false);
        let slash = rig.turn(HarnessId::Codex, "/review", "slash").await;
        assert_eq!(slash.resume.as_deref(), Some("codex-session"));
        queue_warm_prompt(&rig, run, "UNIQUE_CURRENT_REQUEST", "current");
        wait_warm(&rig, &prompts, 2, true).await;
        assert_eq!(prompts.lock().unwrap()[1], "UNIQUE_CURRENT_REQUEST");
        assert_eq!(rig.requests.lock().unwrap().len(), 3, "the runtime stays warm");
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn a_branch_returning_to_a_provider_that_only_saw_a_slash_command_gets_the_source() {
    let rig = rig(None);
    rig.history();
    rig.seam(Some(zeron_doc::ForkKind::Branch), None);
    let slash = rig.turn(HarnessId::Mock, "/review", "slash").await;
    assert_eq!(slash.resume, None);
    let switched = rig.turn(HarnessId::Codex, "Explain", "switch").await;
    assert_eq!(switched.resume, None);
    assert!(switched.prompt.contains("PINEAPPLE"));
    let doc = rig.core.doc_host.open("target").unwrap();
    assert_eq!(
        doc.doc().provider_session(HarnessId::Mock.as_str()).unwrap().seen,
        None,
    );
    let returned = rig.turn(HarnessId::Mock, "Continue", "return").await;
    assert_eq!(returned.resume.as_deref(), Some("mock-session"));
    assert!(returned.prompt.contains("PINEAPPLE"));
    assert!(returned.prompt.ends_with("Continue"));
    assert_eq!(rig.turn(HarnessId::Mock, "Next", "next").await.prompt, "Next");
    rig.core.shutdown().await;
}

#[tokio::test]
async fn stopping_an_unconfirmed_history_steer_leaves_the_history_for_the_next_message() {
    for scoped in [false, true] {
        let rig = rig(None);
        rig.history();
        rig.seam(Some(zeron_doc::ForkKind::Branch), None);
        let prompts = install_warm(&rig, HarnessId::Mock, true, scoped);
        rig.turn(HarnessId::Mock, "/review", "slash").await;
        queue_warm_prompt(&rig, false, "Cancel this request", "cancelled");
        wait_warm(&rig, &prompts, 2, false).await;
        assert!(prompts.lock().unwrap()[1].contains("PINEAPPLE"));
        assert!(rig.core.sessions.stop_turn("target").await.unwrap());
        let doc = rig.core.doc_host.open("target").unwrap();
        assert_eq!(doc.doc().fork_history_session(), None);
        queue_warm_prompt(&rig, false, "Try again", "retry");
        wait_warm(&rig, &prompts, 3, true).await;
        assert!(prompts.lock().unwrap()[2].contains("PINEAPPLE"));
        assert!(prompts.lock().unwrap()[2].ends_with("Try again"));
        assert_eq!(rig.requests.lock().unwrap().len(), 1, "the runtime stays alive");
        assert_eq!(
            doc.doc().fork_history_session().as_deref(),
            Some("mock-session"),
        );
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn immediate_steer_cannot_take_the_openers_history() {
    let rig = rig(None);
    let mut request = rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
    let prompts = install_warm(&rig, HarnessId::Codex, false, false);
    request.harness = Some(HarnessId::Codex);
    request.prompt = "Opening request".into();
    request.resume = None;
    rig.core.sessions.dispatch("target", HarnessId::Codex, request, Some("open".into())).await.unwrap();
    // On the current-thread runtime drive_run hasn't been polled yet.
    let outcome = rig.core.sessions.steer("target", "Immediate steer", Some("steer".into())).await.unwrap();
    assert!(matches!(outcome, zeron_engine::sessions::SteerOutcome::Accepted));
    wait_warm(&rig, &prompts, 2, true).await;
    let delivered = prompts.lock().unwrap().clone();
    assert!(delivered[0].contains("PINEAPPLE"));
    assert!(!delivered[0].contains("Immediate steer"));
    assert_eq!(delivered[1], "Immediate steer");
    rig.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_warm_messages_carry_the_owed_history_only_once() {
    let rig = rig(None);
    rig.history();
    rig.seam(Some(zeron_doc::ForkKind::Branch), None);
    let prompts = install_warm(&rig, HarnessId::Mock, false, false);
    rig.turn(HarnessId::Mock, "/review", "slash").await;
    let barrier = Arc::new(tokio::sync::Barrier::new(3));
    let mut sends = Vec::new();
    for (prompt, id) in [
        ("First concurrent request", "one"),
        ("Second concurrent request", "two"),
    ] {
        let sessions = rig.core.sessions.clone();
        let barrier = barrier.clone();
        sends.push(tokio::spawn(async move {
            barrier.wait().await;
            sessions.steer("target", prompt, Some(id.into())).await.unwrap()
        }));
    }
    barrier.wait().await;
    for send in sends {
        assert!(matches!(
            send.await.unwrap(),
            zeron_engine::sessions::SteerOutcome::Accepted,
        ));
    }
    wait_warm(&rig, &prompts, 3, true).await;
    let delivered = prompts.lock().unwrap()[1..].to_vec();
    assert_eq!(
        delivered.iter().filter(|prompt| prompt.contains("PINEAPPLE")).count(),
        1,
    );
    assert_eq!(rig.requests.lock().unwrap().len(), 1);
    rig.core.shutdown().await;
}

struct FailingStart {
    capture: Capture,
    content: bool,
    status: DoneStatus,
}

#[async_trait]
impl Harness for FailingStart {
    fn id(&self) -> HarnessId { self.capture.id }
    fn display_name(&self) -> &str { "Failing start" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn run(
        &self,
        request: RunRequest,
        _: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let cwd = request.cwd.clone();
        self.capture.requests.lock().unwrap().push(request);
        let session = format!("{}-session", self.id().as_str());
        let assistant_message_id = uuid::Uuid::new_v4().to_string();
        let mut events = vec![AgentEvent::SessionStarted {
            harness: self.id(), model: "capture".into(), tools: vec![], cwd,
            session_id: session.clone(), assistant_message_id: assistant_message_id.clone(),
        }];
        if self.content {
            events.push(AgentEvent::TextDelta { text: "Accepted the prompt".into() });
        }
        // ACP can emit this boundary without producing any content.
        events.push(AgentEvent::AssistantMessageCompleted { assistant_message_id });
        events.push(AgentEvent::Done {
            status: self.status, result: None, error: None, session_id: Some(session),
        });
        Ok(futures::stream::iter(events.into_iter().map(Ok)).boxed())
    }
}

#[tokio::test]
async fn an_open_session_is_not_a_receipt_for_history() {
    for branch in [true, false] {
        for (content, status, received) in [
            (false, DoneStatus::Errored, false),
            (false, DoneStatus::Interrupted, false),
            (true, DoneStatus::Errored, true),
            (false, DoneStatus::Completed, true),
        ] {
            let rig = rig(None);
            let harness = if branch {
                rig.history();
                rig.seam(Some(zeron_doc::ForkKind::Branch), None);
                HarnessId::Mock
            } else {
                rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
                HarnessId::Codex
            };
            rig.core.registry.register(Arc::new(FailingStart {
                capture: Capture { id: harness, requests: rig.requests.clone() },
                content,
                status,
            }));
            let first = rig.turn(harness, "Try this", "failed").await;
            assert!(first.prompt.contains("PINEAPPLE"));
            let doc = rig.core.doc_host.open("target").unwrap();
            assert_eq!(doc.doc().fork_history_session().is_some(), received);
            if !branch {
                assert_eq!(doc.doc().provider_session(harness.as_str()).unwrap().seen.is_some(), received);
            }
            rig.core.registry.register(Arc::new(Capture { id: harness, requests: rig.requests.clone() }));
            let retry = rig.turn(harness, "Try again", "retry").await;
            assert_eq!(retry.resume.as_deref(), Some(format!("{}-session", harness.as_str()).as_str()));
            assert_eq!(retry.prompt.contains("PINEAPPLE"), !received);
            assert_eq!(rig.turn(harness, "Next", "next").await.prompt, "Next");
            rig.core.shutdown().await;
        }
    }
}

struct RecoveryCapture {
    capture: Capture,
    consume: bool,
}

#[async_trait]
impl Harness for RecoveryCapture {
    fn id(&self) -> HarnessId { self.capture.id }
    fn display_name(&self) -> &str { "Recovery capture" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn run(
        &self,
        mut request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if self.consume {
            request.prompt = controls.turn.take_recovery_prompt().expect("prepared recovery history");
        }
        self.capture.run(request, controls).await
    }
}

#[tokio::test]
async fn recovery_replaces_a_resume_delta_with_the_full_side_chat() {
    for switched in [false, true] {
        let rig = rig(Some(ChildKind::Side));
        rig.history();
        rig.seam(Some(zeron_doc::ForkKind::Side), Some("Unfinished main task"));
        rig.turn(HarnessId::Mock, "Earlier side question", "first").await;
        if switched {
            rig.turn(HarnessId::Codex, "Other provider's turn", "second").await;
        }
        rig.core.registry.register(Arc::new(RecoveryCapture {
            capture: Capture { id: HarnessId::Mock, requests: rig.requests.clone() },
            consume: true,
        }));
        let delivered = rig.turn(HarnessId::Mock, "Current question", "current").await;
        assert_eq!(delivered.resume.as_deref(), Some("mock-session"));
        assert!(delivered.prompt.contains("side chat"));
        assert!(delivered.prompt.contains("do not continue or redo the main task"));
        assert!(delivered.prompt.contains("currently working on: Unfinished main task"));
        assert!(delivered.prompt.contains("Remember PINEAPPLE"));
        assert!(delivered.prompt.contains("Earlier side question"));
        assert_eq!(delivered.prompt.contains("Other provider's turn"), switched);
        assert!(!delivered.prompt.contains("While you were away"));
        assert_eq!(delivered.prompt.matches("<conversation>").count(), 1);
        assert_eq!(delivered.prompt.matches("Current question").count(), 1);
        assert!(delivered.prompt.ends_with("Current question"));
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn recovery_omissions_are_published_only_when_the_driver_uses_the_prompt() {
    for consume in [false, true] {
        let rig = rig(None);
        rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "first").await;
        for at in 0..24 {
            rig.push(&format!("history-{at}"), MessageRole::Assistant, &"x".repeat(8_000));
        }
        rig.core.registry.register(Arc::new(RecoveryCapture {
            capture: Capture { id: HarnessId::Mock, requests: rig.requests.clone() },
            consume,
        }));
        let delivered = rig.turn(HarnessId::Mock, "Continue", "current").await;
        let omitted = rig.entries().into_iter().find(|entry| entry.id == "current").unwrap().context_omitted;
        assert_eq!(omitted.is_some_and(|count| count > 0), consume);
        if consume {
            assert!(delivered.prompt.contains("PINEAPPLE"));
            assert!(delivered.prompt.ends_with("Continue"));
        } else {
            assert_eq!(delivered.prompt, "Continue");
        }
        rig.core.shutdown().await;
    }
}

struct ReplacementCapture {
    capture: Capture,
    status: DoneStatus,
    content: bool,
    warm_prompts: Option<Arc<Mutex<Vec<String>>>>,
}

#[async_trait]
impl Harness for ReplacementCapture {
    fn id(&self) -> HarnessId { self.capture.id }
    fn display_name(&self) -> &str { "Replacement capture" }
    fn supports_steering(&self) -> bool { self.warm_prompts.is_some() }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn deterministic_turn_end(&self) -> bool { self.warm_prompts.is_some() }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn run(
        &self,
        mut request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        request.prompt = controls.turn.take_recovery_prompt().expect("prepared recovery");
        let session = "replacement-session".to_owned();
        let mut events = vec![Ok(AgentEvent::SessionStarted {
            harness: self.id(), model: "replacement".into(), tools: vec![],
            cwd: request.cwd.clone(), session_id: session.clone(),
            assistant_message_id: uuid::Uuid::new_v4().to_string(),
        })];
        if self.content {
            events.push(Ok(AgentEvent::TextDelta { text: "Accepted".into() }));
        }
        events.push(Ok(AgentEvent::Done {
            status: self.status, result: None, error: None, session_id: Some(session.clone()),
        }));
        if let Some(prompts) = &self.warm_prompts {
            prompts.lock().unwrap().push(request.prompt.clone());
        }
        self.capture.requests.lock().unwrap().push(request);
        let first = futures::stream::iter(events);
        let Some(prompts) = self.warm_prompts.clone() else { return Ok(first.boxed()) };
        let later = futures::stream::unfold(controls, move |mut controls| {
            let prompts = prompts.clone();
            let session = session.clone();
            async move {
                let message = controls.steering.recv().await?;
                prompts.lock().unwrap().push(message.prompt);
                let mut events = vec![Ok(AgentEvent::Steered {
                    assistant_message_id: None,
                    next_assistant_message_id: Some(uuid::Uuid::new_v4().to_string()),
                })];
                events.extend(warm_answer(&session));
                Some((futures::stream::iter(events), controls))
            }
        }).flatten();
        Ok(first.chain(later).boxed())
    }
}

#[tokio::test]
async fn replacement_preserves_owed_full_recovery_across_restart() {
    for kind in [None, Some(zeron_doc::ForkKind::Branch), Some(zeron_doc::ForkKind::Side)] {
        for switched in [false, true] {
            for (command, status) in [
                (false, DoneStatus::Errored),
                (false, DoneStatus::Interrupted),
                (true, DoneStatus::Completed),
            ] {
                let rig = rig(None);
                rig.history();
                if let Some(kind) = kind { rig.seam(Some(kind), None); }
                rig.turn(HarnessId::Mock, "POST_FORK_QUESTION", "first").await;
                if switched {
                    rig.turn(HarnessId::Codex, "MANGO_OTHER_PROVIDER", "second").await;
                }
                rig.core.registry.register(Arc::new(ReplacementCapture {
                    capture: Capture { id: HarnessId::Mock, requests: rig.requests.clone() },
                    status, content: command, warm_prompts: None,
                }));
                let prompt = if command { "/review" } else { "Failed replacement" };
                let replacement = rig.turn(HarnessId::Mock, prompt, "replacement").await;
                if command {
                    assert_eq!(replacement.prompt, "/review");
                } else {
                    assert!(replacement.prompt.contains("POST_FORK_QUESTION"));
                }
                let doc = rig.core.doc_host.open("target").unwrap();
                assert!(doc.doc().provider_session("mock").unwrap().recovery_owed);
                rig.core.shutdown().await;
                drop(doc);
                drop(rig.core);
                let registry = Arc::new(HarnessRegistry::new());
                registry.register(Arc::new(Capture { id: HarnessId::Mock, requests: rig.requests.clone() }));
                let core = EngineCore::assemble(rig._dir.path(), registry, HarnessId::Mock, None).unwrap();
                let retry = captured_turn(&core, &rig.requests, "target", HarnessId::Mock, "Try again", "retry").await;
                assert_eq!(retry.resume.as_deref(), Some("replacement-session"));
                assert!(retry.prompt.contains("PINEAPPLE"));
                assert!(retry.prompt.contains("POST_FORK_QUESTION"));
                assert_eq!(retry.prompt.contains("MANGO_OTHER_PROVIDER"), switched);
                assert_eq!(retry.prompt.contains("side chat"), kind == Some(zeron_doc::ForkKind::Side));
                assert!(!core.doc_host.open("target").unwrap().doc().provider_session("mock").unwrap().recovery_owed);
                assert_eq!(captured_turn(&core, &rig.requests, "target", HarnessId::Mock, "Next", "next").await.prompt, "Next");
                core.shutdown().await;
            }
        }
    }
}

#[tokio::test]
async fn accepted_replacement_history_is_received_even_if_the_turn_later_errors() {
    for switched in [false, true] {
        let rig = rig(None);
        rig.history();
        rig.seam(Some(zeron_doc::ForkKind::Side), None);
        rig.turn(HarnessId::Mock, "POST_FORK_QUESTION", "first").await;
        if switched {
            rig.turn(HarnessId::Codex, "MANGO_OTHER_PROVIDER", "second").await;
        }
        rig.core.registry.register(Arc::new(ReplacementCapture {
            capture: Capture { id: HarnessId::Mock, requests: rig.requests.clone() },
            status: DoneStatus::Errored, content: true, warm_prompts: None,
        }));
        let replacement = rig.turn(HarnessId::Mock, "Recover", "replacement").await;
        assert!(replacement.prompt.contains("POST_FORK_QUESTION"));
        let doc = rig.core.doc_host.open("target").unwrap();
        assert!(!doc.doc().provider_session("mock").unwrap().recovery_owed);
        assert_eq!(doc.doc().fork_history_session().as_deref(), Some("replacement-session"));
        rig.core.registry.register(Arc::new(Capture { id: HarnessId::Mock, requests: rig.requests.clone() }));
        assert_eq!(rig.turn(HarnessId::Mock, "Next", "next").await.prompt, "Next");
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn replacement_commands_leave_full_history_for_a_warm_message() {
    for switched in [false, true] {
        let rig = rig(None);
        rig.history();
        rig.seam(Some(zeron_doc::ForkKind::Side), None);
        rig.turn(HarnessId::Mock, "POST_FORK_QUESTION", "first").await;
        if switched {
            rig.turn(HarnessId::Codex, "MANGO_OTHER_PROVIDER", "second").await;
        }
        let prompts = Arc::new(Mutex::new(Vec::new()));
        rig.core.registry.register(Arc::new(ReplacementCapture {
            capture: Capture { id: HarnessId::Mock, requests: rig.requests.clone() },
            status: DoneStatus::Completed,
            content: true, warm_prompts: Some(prompts.clone()),
        }));
        let delivered = rig.turn(HarnessId::Mock, "/review", "replacement").await;
        assert_eq!(delivered.prompt, "/review");
        assert!(rig.core.doc_host.open("target").unwrap().doc().provider_session("mock").unwrap().recovery_owed);
        queue_warm_prompt(&rig, false, "Retry in the warm session", "retry");
        wait_warm(&rig, &prompts, 2, true).await;
        let retry = prompts.lock().unwrap()[1].clone();
        assert!(retry.contains("PINEAPPLE"));
        assert!(retry.contains("POST_FORK_QUESTION"));
        assert_eq!(retry.contains("MANGO_OTHER_PROVIDER"), switched);
        queue_warm_prompt(&rig, false, "Next", "next");
        wait_warm(&rig, &prompts, 3, true).await;
        assert_eq!(prompts.lock().unwrap()[2], "Next");
        assert_eq!(rig.requests.lock().unwrap().len(), if switched { 3 } else { 2 });
        rig.core.shutdown().await;
    }
}

#[test]
fn old_provider_marks_default_to_no_recovery_and_pending_marks_round_trip() {
    let old: zeron_doc::ProviderSessionMark = serde_json::from_value(serde_json::json!({
        "sessionId": "old-session", "cwd": "/tmp", "seen": "old-message",
    })).unwrap();
    assert!(!old.recovery_owed);
    let doc = zeron_doc::SessionDoc::init("recovery").unwrap();
    doc.set_provider_session("mock", &old).unwrap();
    doc.set_provider_recovery_owed("mock", true).unwrap();
    let restored = zeron_doc::SessionDoc::init("recovery").unwrap();
    restored.import(&doc.export_snapshot().unwrap()).unwrap();
    let mark = restored.provider_session("mock").unwrap();
    assert!(mark.recovery_owed);
    assert_eq!(mark.session_id, old.session_id);
    assert_eq!(mark.seen, old.seen);
}

struct ReceiptStream {
    capture: Capture,
    events: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<Result<AgentEvent, HarnessError>>>>,
}

#[async_trait]
impl Harness for ReceiptStream {
    fn id(&self) -> HarnessId { self.capture.id }
    fn display_name(&self) -> &str { "Receipt stream" }
    fn supports_steering(&self) -> bool { false }
    fn steering_mode(&self) -> SteeringMode { SteeringMode::TurnBoundary }
    fn reasoning_levels(&self) -> &[ReasoningLevel] { &[] }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> { Ok(vec![]) }
    async fn run(
        &self,
        request: RunRequest,
        _: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.capture.requests.lock().unwrap().push(request);
        let events = self.events.lock().unwrap().take().unwrap();
        Ok(futures::stream::unfold(events, |mut events| async move {
            events.recv().await.map(|event| (event, events))
        }).boxed())
    }
}

#[tokio::test]
async fn accepted_history_is_not_recorded_again_for_every_delta() {
    for late_session in [false, true] {
        let rig = rig(None);
        let mut request = rig.turn(HarnessId::Mock, "Remember PINEAPPLE", "old").await;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        rig.core.registry.register(Arc::new(ReceiptStream {
            capture: Capture { id: HarnessId::Codex, requests: rig.requests.clone() },
            events: Mutex::new(Some(rx)),
        }));
        request.prompt = "Continue".into();
        request.harness = Some(HarnessId::Codex);
        request.resume = None;
        rig.core.sessions.dispatch("target", HarnessId::Codex, request, Some("new".into())).await.unwrap();
        let (_, mut events) = rig.core.sessions.subscribe("target", 0).unwrap();
        let started = AgentEvent::SessionStarted {
            harness: HarnessId::Codex, model: "capture".into(), tools: vec![], cwd: "/tmp".into(),
            session_id: "receipt-session".into(), assistant_message_id: "receipt-answer".into(),
        };
        if !late_session {
            tx.send(Ok(started.clone())).unwrap();
        }
        tx.send(Ok(AgentEvent::TextDelta { text: "Accepted".into() })).unwrap();
        if late_session {
            tx.send(Ok(started)).unwrap();
        }
        let handle = rig.core.doc_host.open("target").unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while !handle.doc().provider_session("codex").is_some_and(|mark| mark.seen.is_some()) {
                events.recv().await.unwrap();
            }
        }).await.unwrap();
        handle.doc().set_keep_read_cache(false);
        let before = handle.doc().entries_read();
        for _ in 0..1000 {
            tx.send(Ok(AgentEvent::TextDelta { text: " delta".into() })).unwrap();
        }
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            let mut deltas = 0;
            while deltas < 1000 {
                if matches!(events.recv().await.unwrap().event, AgentEvent::TextDelta { text } if text == " delta") {
                    deltas += 1;
                }
            }
        }).await.unwrap();
        // With a cold cache each redundant receipt reads the entire transcript.
        assert!(handle.doc().entries_read() - before < 1000);
        tx.send(Ok(AgentEvent::Done {
            status: DoneStatus::Completed, result: None, error: None,
            session_id: Some("receipt-session".into()),
        })).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            while rig.core.sessions.running_turn("target").is_some()
                || !handle.doc().provider_session("codex").is_some_and(|mark| {
                    mark.seen.as_deref().is_some_and(|seen| seen != "new")
                })
            {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
        }).await.unwrap();
        rig.core.shutdown().await;
    }
}
