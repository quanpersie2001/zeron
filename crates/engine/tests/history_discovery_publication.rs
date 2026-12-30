use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::{StreamExt, stream::BoxStream};
use tokio::sync::{Semaphore, mpsc};
use zeron_doc::{
    MessagePart, MessageRole, SessionCommandPayload, SessionCommandStatus, SessionMessageEntry,
};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SlashCommand,
};

struct Discovery {
    entered: Arc<Semaphore>,
    release: Arc<Semaphore>,
    events: Arc<Mutex<Option<mpsc::UnboundedSender<Result<AgentEvent, HarnessError>>>>>,
    fail: bool,
}

#[async_trait]
impl Harness for Discovery {
    fn id(&self) -> HarnessId {
        HarnessId::Opencode
    }
    fn display_name(&self) -> &str {
        "Discovery publication fixture"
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
        self.entered.add_permits(1);
        self.release.acquire().await.unwrap().forget();
        if self.fail {
            return Err(HarnessError::Protocol("discovery failed".into()));
        }
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let (tx, rx) = mpsc::unbounded_channel();
        *self.events.lock().unwrap() = Some(tx.clone());
        tx.send(Ok(AgentEvent::SessionStarted {
            harness: HarnessId::Opencode,
            model: "fixture".into(),
            tools: vec![],
            cwd: request.cwd,
            session_id: "provider".into(),
            assistant_message_id: "answer".into(),
        }))
        .unwrap();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => break,
                    message = controls.steering.recv() => {
                        let Some(_) = message else { break };
                        let _ = tx.send(Ok(AgentEvent::Steered {
                            assistant_message_id: None, next_assistant_message_id: Some("next-answer".into()),
                        }));
                        let _ = tx.send(Ok(AgentEvent::TextDelta { text: "Next answer".into() }));
                        let _ = tx.send(Ok(done()));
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

fn done() -> AgentEvent {
    AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some("provider".into()),
    }
}

fn request(prompt: &str) -> RunRequest {
    serde_json::from_value(serde_json::json!({
        "prompt": prompt, "harness": "opencode", "cwd": "/tmp", "sandbox": "workspace-write", "autoApprove": true,
    })).unwrap()
}

async fn until(mut ready: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn queued_discovery_cannot_publish_a_future_user_into_a_previous_answer() {
    for steer in [false, true] {
        for outcome in ["success", "failure", "cancelled"] {
            let fail = outcome == "failure";
            let cancelled = outcome == "cancelled";
            let dir = tempfile::tempdir().unwrap();
            let entered = Arc::new(Semaphore::new(0));
            let release = Arc::new(Semaphore::new(0));
            let events = Arc::new(Mutex::new(None));
            let registry = Arc::new(HarnessRegistry::new());
            registry.register(Arc::new(Discovery {
                entered: entered.clone(),
                release: release.clone(),
                events: events.clone(),
                fail,
            }));
            let core =
                EngineCore::assemble(dir.path(), registry.clone(), HarnessId::Opencode, None)
                    .unwrap();
            core.workspace
                .create_chat(
                    "source",
                    None,
                    Some(&core.device_id),
                    None,
                    Some("/tmp".into()),
                )
                .unwrap();
            let source = core.doc_host.open("source").unwrap();
            source
                .doc()
                .push_message(&SessionMessageEntry {
                    id: "copied-user".into(),
                    role: MessageRole::User,
                    parts: vec![MessagePart::Text {
                        id: "copied-text".into(),
                        text: "Remember copied context".into(),
                    }],
                    created_at: 0,
                    device_id: core.device_id.clone(),
                    status: None,
                    continuation_of: None,
                    duration_ms: None,
                    turn: None,
                    context_omitted: None,
                })
                .unwrap();
            // A native command leaves the copied history owed to the next ordinary send.
            source
                .doc()
                .push_message(&SessionMessageEntry {
                    id: "fork".into(),
                    role: MessageRole::System,
                    parts: vec![MessagePart::Fork {
                        id: "fork".into(),
                        source_chat_id: "original".into(),
                        source_title: "Original".into(),
                        fork_kind: Some(zeron_doc::ForkKind::Branch),
                        through_entry_id: None,
                        running_request: None,
                    }],
                    created_at: 1,
                    device_id: core.device_id.clone(),
                    status: None,
                    continuation_of: None,
                    duration_ms: None,
                    turn: None,
                    context_omitted: None,
                })
                .unwrap();
            let native = zeron_proto::invocation::Invocation::Command {
                name: "init".into(),
            }
            .link();
            core.sessions
                .dispatch(
                    "source",
                    HarnessId::Opencode,
                    request(&native),
                    Some("first".into()),
                )
                .await
                .unwrap();
            until(|| {
                events.lock().unwrap().is_some()
                    && core.sessions.running_turn("source").as_deref() == Some("first")
            })
            .await;
            let payload = if steer {
                SessionCommandPayload::Steer {
                    prompt: "/unknown FUTURE_USER".into(),
                    message_id: Some("future".into()),
                }
            } else {
                SessionCommandPayload::Run {
                    request: request("/unknown FUTURE_USER"),
                    message_id: "future".into(),
                }
            };
            let command = core.doc_host.queue_command("source", payload).unwrap();
            tokio::time::timeout(Duration::from_secs(5), entered.acquire())
                .await
                .unwrap()
                .unwrap()
                .forget();
            assert!(
                !source
                    .doc()
                    .read_entries()
                    .unwrap()
                    .iter()
                    .any(|entry| entry.id == "future")
            );
            let tx = events.lock().unwrap().clone().unwrap();
            tx.send(Ok(AgentEvent::TextDelta {
                text: "Previous answer".into(),
            }))
            .unwrap();
            tx.send(Ok(done())).unwrap();
            until(|| {
                source.doc().read_entries().unwrap().iter().any(|entry| {
                    entry
                        .turn
                        .as_ref()
                        .is_some_and(|turn| turn.opened_by == "first")
                })
            })
            .await;
            let answer = source
                .doc()
                .read_entries()
                .unwrap()
                .iter()
                .find(|entry| {
                    entry
                        .turn
                        .as_ref()
                        .is_some_and(|turn| turn.opened_by == "first")
                })
                .unwrap()
                .id
                .clone();
            for after in [false, true] {
                if after {
                    if cancelled {
                        // The update cancels the in-flight catalog future.
                        registry.begin_update(HarnessId::Opencode);
                    } else {
                        release.add_permits(1);
                    }
                    until(|| {
                        source.doc().read_commands().unwrap().iter().any(|entry| {
                            entry.id == command && entry.status != SessionCommandStatus::Pending
                        })
                    })
                    .await;
                }
                let target = format!("branch-{after}");
                zeron_rpc::memory_client(core.rpc_service()).call(zeron_rpc::methods::CREATE_FROM_HISTORY, serde_json::json!({
                    "chatId": target, "sourceChatId": "source", "mode": "branch", "throughEntryId": answer,
                    "targetDeviceId": core.device_id,
                })).await.unwrap();
                let copied = core
                    .doc_host
                    .open(&target)
                    .unwrap()
                    .doc()
                    .read_entries()
                    .unwrap();
                assert!(copied.iter().any(|entry| entry.id == "first"));
                assert!(
                    !copied.iter().any(|entry| entry.id == "future"),
                    "steer={steer}, fail={fail}, after={after}"
                );
            }
            if cancelled {
                registry.end_update(HarnessId::Opencode);
            }
            if fail || cancelled {
                assert!(
                    !source
                        .doc()
                        .read_entries()
                        .unwrap()
                        .iter()
                        .any(|entry| entry.id == "future")
                );
            } else {
                until(|| {
                    source.doc().read_entries().unwrap().iter().any(|entry| {
                        entry
                            .turn
                            .as_ref()
                            .is_some_and(|turn| turn.opened_by == "future")
                    })
                })
                .await;
            }
            core.shutdown().await;
        }
    }
}
