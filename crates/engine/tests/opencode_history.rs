use std::sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering}};
use std::time::Duration;

use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use tokio::sync::mpsc;
use zeron_doc::{MessagePart, MessageRole, SessionMessageEntry};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SlashCommand,
};

struct OpenCode {
    prompts: Arc<Mutex<Vec<String>>>,
    discoveries: Arc<AtomicUsize>,
    fail_discovery: bool,
}

#[async_trait]
impl Harness for OpenCode {
    fn id(&self) -> HarnessId {
        HarnessId::Opencode
    }
    fn display_name(&self) -> &str {
        "OpenCode history fixture"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> zeron_proto::SteeringMode {
        zeron_proto::SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn commands_for(&self, _: &std::path::Path) -> Result<Vec<SlashCommand>, HarnessError> {
        self.discoveries.fetch_add(1, Ordering::SeqCst);
        if self.fail_discovery {
            return Err(HarnessError::Protocol("catalog unavailable".into()));
        }
        Ok(vec![SlashCommand {
            name: "init".into(),
            description: String::new(),
            input_hint: None,
        }])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.prompts.lock().unwrap().push(request.prompt);
        let prompts = self.prompts.clone();
        let (tx, rx) = mpsc::unbounded_channel();
        tx.send(Ok(AgentEvent::SessionStarted {
            harness: HarnessId::Opencode,
            model: "fixture".into(),
            tools: vec![],
            cwd: request.cwd,
            session_id: "opencode-history".into(),
            assistant_message_id: "a1".into(),
        }))
        .unwrap();
        tx.send(Ok(AgentEvent::Done {
            status: DoneStatus::Completed,
            result: None,
            error: None,
            session_id: Some("opencode-history".into()),
        }))
        .unwrap();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => break,
                    message = controls.steering.recv() => {
                        let Some(message) = message else { break };
                        prompts.lock().unwrap().push(message.prompt);
                        if tx.send(Ok(AgentEvent::Steered {
                            assistant_message_id: None, next_assistant_message_id: None,
                        })).is_err() { break }
                        let _ = tx.send(Ok(AgentEvent::Done {
                            status: DoneStatus::Completed, result: None, error: None,
                            session_id: Some("opencode-history".into()),
                        }));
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

fn request(prompt: &str) -> RunRequest {
    serde_json::from_value(serde_json::json!({
        "prompt": prompt, "harness": "opencode", "model": null, "reasoning": null,
        "cwd": "/tmp", "sandbox": "workspace-write", "resume": null, "autoApprove": true,
    }))
    .unwrap()
}

fn entry(id: &str, role: MessageRole, parts: Vec<MessagePart>) -> SessionMessageEntry {
    SessionMessageEntry {
        id: id.into(),
        role,
        parts,
        created_at: 1,
        device_id: "fixture".into(),
        status: None,
        continuation_of: None,
        duration_ms: None,
        turn: None,
        context_omitted: None,
    }
}

async fn wait(core: &EngineCore, prompts: &Arc<Mutex<Vec<String>>>, count: usize) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if prompts.lock().unwrap().len() >= count
                && core
                    .sessions
                    .session_status("branch")
                    .is_some_and(|session| session.status == zeron_proto::SessionStatus::Idle)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn unknown_opencode_slash_text_gets_history_on_cold_and_warm_sends() {
    // A typed command and a selected command both defer history. Exercise the two
    // warm send APIs independently as well as an unknown command on a fresh run.
    for mode in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let prompts = Arc::new(Mutex::new(Vec::new()));
        let discoveries = Arc::new(AtomicUsize::new(0));
        let registry = HarnessRegistry::new();
        registry.register(Arc::new(OpenCode {
            prompts: prompts.clone(),
            discoveries: discoveries.clone(),
            fail_discovery: false,
        }));
        let registry = Arc::new(registry);
        let core =
            EngineCore::assemble(dir.path(), registry.clone(), HarnessId::Opencode, None).unwrap();
        core.workspace
            .create_chat(
                "branch",
                None,
                Some(&core.device_id),
                None,
                Some("/tmp".into()),
            )
            .unwrap();
        let handle = core.doc_host.open("branch").unwrap();
        handle
            .doc()
            .push_message(&entry(
                "old",
                MessageRole::User,
                vec![MessagePart::Text {
                    id: "old-text".into(),
                    text: "Remember COPIED_HISTORY".into(),
                }],
            ))
            .unwrap();
        handle
            .doc()
            .push_message(&entry(
                "fork",
                MessageRole::System,
                vec![MessagePart::Fork {
                    id: "seam".into(),
                    source_chat_id: "source".into(),
                    source_title: "Source".into(),
                    fork_kind: Some(zeron_doc::ForkKind::Branch),
                    through_entry_id: None,
                    running_request: None,
                }],
            ))
            .unwrap();
        let unknown = "/unknown explain the failure";
        let selected = zeron_proto::invocation::Invocation::Command {
            name: "init".into(),
        }
        .link();
        let opener = match mode {
            0 => unknown,
            1 => "/init",
            _ => &selected,
        };
        core.sessions
            .dispatch(
                "branch",
                HarnessId::Opencode,
                request(opener),
                Some("first".into()),
            )
            .await
            .unwrap();
        wait(&core, &prompts, 1).await;
        if mode > 0 {
            let first = prompts.lock().unwrap()[0].clone();
            assert_eq!(
                zeron_proto::invocation::harness_prompt(&first, HarnessId::Opencode),
                "/init"
            );
            assert!(!first.contains("COPIED_HISTORY"));
            assert!(handle.doc().fork_history_session().is_none());
            if mode == 1 {
                core.sessions
                    .dispatch(
                        "branch",
                        HarnessId::Opencode,
                        request(unknown),
                        Some("next".into()),
                    )
                    .await
                    .unwrap();
            } else {
                core.sessions
                    .steer("branch", unknown, Some("next".into()))
                    .await
                    .unwrap();
            }
            wait(&core, &prompts, 2).await;
        }
        let delivered = prompts.lock().unwrap().last().unwrap().clone();
        assert!(
            delivered.contains("COPIED_HISTORY"),
            "mode {mode}: {delivered}"
        );
        assert!(delivered.ends_with(unknown));
        assert_eq!(
            handle.doc().fork_history_session().as_deref(),
            Some("opencode-history")
        );
        let expected_discoveries = if mode == 1 { 2 } else { 1 };
        assert_eq!(discoveries.load(Ordering::SeqCst), expected_discoveries);
        core.sessions.dispatch(
            "branch", HarnessId::Opencode, request("/init after replay"), Some("after-replay".into()),
        ).await.unwrap();
        wait(&core, &prompts, if mode == 0 { 2 } else { 3 }).await;
        assert_eq!(discoveries.load(Ordering::SeqCst), expected_discoveries);
        registry.begin_update(HarnessId::Opencode);
        let during_update = tokio::time::timeout(
            Duration::from_secs(1),
            core.sessions.steer("branch", unknown, Some("during-update".into())),
        )
        .await
        .expect("command resolution must not wait on the parked runtime's update lease");
        registry.end_update(HarnessId::Opencode);
        assert_eq!(during_update.unwrap(), zeron_engine::SteerOutcome::DeferredByUpdate);
        assert_eq!(discoveries.load(Ordering::SeqCst), expected_discoveries);
        core.shutdown().await;
    }
}

#[tokio::test]
async fn ordinary_cold_and_warm_slash_sends_do_not_probe_a_failing_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let prompts = Arc::new(Mutex::new(Vec::new()));
    let discoveries = Arc::new(AtomicUsize::new(0));
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(OpenCode {
        prompts: prompts.clone(),
        discoveries: discoveries.clone(),
        fail_discovery: true,
    }));
    let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Opencode, None)
        .unwrap();
    core.workspace.create_chat(
        "branch", None, Some(&core.device_id), None, Some("/tmp".into()),
    ).unwrap();
    for (index, prompt) in ["/init", "/unknown normal warm dispatch", "/init normal steer"]
        .into_iter().enumerate()
    {
        if index == 2 {
            assert_eq!(
                core.sessions.steer("branch", prompt, Some(format!("user-{index}"))).await.unwrap(),
                zeron_engine::SteerOutcome::Accepted
            );
        } else {
            core.sessions.dispatch(
                "branch", HarnessId::Opencode, request(prompt), Some(format!("user-{index}")),
            ).await.unwrap();
        }
        wait(&core, &prompts, index + 1).await;
        assert_eq!(prompts.lock().unwrap()[index], prompt);
        assert_eq!(discoveries.load(Ordering::SeqCst), 0);
    }
    core.sessions.terminate("branch").await.unwrap();
    core.sessions.dispatch(
        "branch", HarnessId::Opencode, request("/init resumed cold send"), Some("cold-again".into()),
    ).await.unwrap();
    wait(&core, &prompts, 4).await;
    assert_eq!(discoveries.load(Ordering::SeqCst), 0);
    core.shutdown().await;
}
