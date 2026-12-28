use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode,
};

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct ResetLaunch;

impl Drop for ResetLaunch {
    fn drop(&mut self) {
        for id in [HarnessId::Codex, HarnessId::Opencode] {
            zeron_harness::agent_launch::set(id, Default::default());
        }
    }
}

fn set_args(id: HarnessId, args: &[&str]) {
    zeron_harness::agent_launch::set(
        id,
        zeron_harness::agent_launch::AgentLaunch {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            ..Default::default()
        },
    );
}

#[derive(Default)]
struct Seen {
    prewarms: Vec<String>,
    discarded: Vec<String>,
    runs: Vec<(String, RunRequest)>,
    steers: Vec<String>,
    interruptions: usize,
}

struct Agent {
    id: HarnessId,
    seen: Arc<Mutex<Seen>>,
    release: tokio::sync::watch::Sender<u64>,
}

fn done() -> AgentEvent {
    AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some("provider-session".into()),
    }
}

impl Agent {
    fn process(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> BoxStream<'static, Result<AgentEvent, HarnessError>> {
        let id = self.id;
        let seen = self.seen.clone();
        let mut released = self.release.subscribe();
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let send = |event| tx.send(Ok(event)).is_ok();
            let text = |prompt: &str| AgentEvent::TextDelta {
                text: format!("on it: {prompt}"),
            };
            let steered = |prompt: &str| {
                send(AgentEvent::Steered {
                    assistant_message_id: None,
                    next_assistant_message_id: None,
                }) && send(text(prompt))
                    && send(done())
            };
            if !send(AgentEvent::SessionStarted {
                harness: id,
                model: "agent".into(),
                tools: vec![],
                cwd: request.cwd,
                session_id: "provider-session".into(),
                assistant_message_id: "a0".into(),
            }) || !send(text(&request.prompt))
            {
                return;
            }

            // Keep receiving steers during a held turn, but acknowledge them
            // only once the test lets that turn finish.
            let mut holding = request.prompt.contains("hold");
            let mut pending = Vec::<String>::new();
            if !holding && !send(done()) {
                return;
            }
            loop {
                tokio::select! {
                    biased;
                    _ = controls.interrupt.cancelled() => {
                        seen.lock().unwrap().interruptions += 1;
                        send(AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: None,
                        });
                        return;
                    }
                    changed = released.changed(), if holding => {
                        if changed.is_err() || !send(done()) {
                            return;
                        }
                        holding = false;
                        for prompt in pending.drain(..) {
                            if !steered(&prompt) { return; }
                        }
                    }
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        seen.lock().unwrap().steers.push(steer.prompt.clone());
                        if holding {
                            pending.push(steer.prompt);
                        } else if !steered(&steer.prompt) {
                            return;
                        }
                    }
                }
            }
        });
        futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) })
            .boxed()
    }
}

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        self.id
    }
    fn display_name(&self) -> &str {
        "Agent"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    fn prewarms(&self) -> bool {
        true
    }
    async fn prewarm(&self, key: &str, _: RunRequest) -> Result<(), HarnessError> {
        self.seen.lock().unwrap().prewarms.push(key.to_owned());
        Ok(())
    }
    async fn run_warm(
        &self,
        key: &str,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        // Only the engine should decide a launch changed, not this fixture.
        self.seen
            .lock()
            .unwrap()
            .runs
            .push((key.to_owned(), request.clone()));
        Ok(self.process(request, controls))
    }
    async fn discard_warm(&self, key: &str) {
        self.seen.lock().unwrap().discarded.push(key.to_owned());
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.seen
            .lock()
            .unwrap()
            .runs
            .push((String::new(), request.clone()));
        Ok(self.process(request, controls))
    }
    async fn run_title(
        &self,
        _request: RunRequest,
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        Ok(futures::stream::iter(vec![
            Ok(AgentEvent::TextDelta {
                text: "Title".into(),
            }),
            Ok(AgentEvent::Done {
                status: DoneStatus::Completed,
                result: None,
                error: None,
                session_id: None,
            }),
        ])
        .boxed())
    }
}

struct Rig {
    core: EngineCore,
    seen: Arc<Mutex<Seen>>,
    project: tempfile::TempDir,
    _data: tempfile::TempDir,
    release: tokio::sync::watch::Sender<u64>,
}

fn rig() -> Rig {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (release, _) = tokio::sync::watch::channel(0u64);
    let registry = HarnessRegistry::new();
    for id in [HarnessId::Mock, HarnessId::Codex, HarnessId::Opencode] {
        registry.register(Arc::new(Agent {
            id,
            seen: seen.clone(),
            release: release.clone(),
        }));
    }
    let core = EngineCore::assemble(data.path(), Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    core.sessions.set_no_ipc_port();
    Rig {
        core,
        seen,
        project,
        _data: data,
        release,
    }
}

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..300 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never: {what}");
}

impl Rig {
    fn request(&self, harness: HarnessId, prompt: &str) -> RunRequest {
        serde_json::from_value(serde_json::json!({
            "prompt": prompt,
            "harness": harness,
            "model": (harness == HarnessId::Codex).then_some("gpt-5.4"),
            "cwd": self.project.path(),
            "sandbox": "workspace-write",
        }))
        .unwrap()
    }

    async fn rpc(&self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let client = zeron_rpc::memory_client(self.core.rpc_service());
        client.call(method, params).await.expect(method)
    }

    async fn warm(&self, chat: &str, request: RunRequest) -> serde_json::Value {
        self.rpc(
            "WarmStart",
            serde_json::json!({ "chatId": chat, "request": request, "typed": true }),
        )
        .await
    }

    async fn queue(&self, chat: &str, request: RunRequest) {
        let prompt = &request.prompt;
        self.rpc(
            "QueueCommand",
            serde_json::json!({ "chatId": chat, "command": { "kind": "run", "messageId": format!("m-{}", prompt.len()), "request": request } }),
        )
        .await;
        wait_for(&format!("the provider saw {prompt:?}"), || {
            let seen = self.seen.lock().unwrap();
            seen.runs.iter().any(|(_, r)| &r.prompt == prompt) || seen.steers.contains(prompt)
        })
        .await;
    }

    async fn send_with(&self, chat: &str, request: RunRequest) {
        let device = self.core.device_id.clone();
        self.rpc(
            "Mutate",
            serde_json::json!({ "op": "createChat", "chatId": chat, "deviceId": device, "cwd": request.cwd }),
        )
        .await;
        self.queue(chat, request).await;
    }

    async fn wait_parked(&self, chat: &str) {
        wait_for("the completed turn parked", || {
            !self.core.sessions.turn_in_flight(chat) && self.core.sessions.live_run_steerable(chat)
        })
        .await;
    }

    fn release(&self) {
        self.release.send_modify(|released| *released += 1);
    }
}

const CHAT: &str = "0f3b2a1c-9d4e-4c5b-8a7f-123456789abc";

#[tokio::test]
async fn a_warm_start_made_before_the_change_is_discarded() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    let mut request = rig.request(HarnessId::Codex, "");
    assert_eq!(rig.warm(CHAT, request.clone()).await["outcome"], "started");
    set_args(HarnessId::Codex, &["--launch-change"]);
    request.prompt = "after the launch change".into();
    rig.send_with(CHAT, request).await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.prewarms.len(), 1);
    assert_eq!(seen.discarded, seen.prewarms);
    assert_eq!(seen.runs[0].0, "", "a runtime of its own");
}

#[tokio::test]
async fn an_idle_chat_starts_a_new_process_that_resumes_the_same_session() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send_with(CHAT, rig.request(HarnessId::Codex, "first"))
        .await;
    rig.wait_parked(CHAT).await;
    set_args(HarnessId::Codex, &["--launch-change"]);
    rig.queue(
        CHAT,
        rig.request(HarnessId::Codex, "after the launch change"),
    )
    .await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "a new process starts");
    assert_eq!(seen.runs[1].1.prompt, "after the launch change");
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
    assert!(
        !seen
            .steers
            .iter()
            .any(|prompt| prompt == "after the launch change")
    );
}

#[tokio::test]
async fn a_change_during_a_turn_waits_and_applies_on_the_message_after() {
    let _serial = SERIAL.lock().await;
    for (harness, args) in [
        (HarnessId::Codex, &["--launch-change"][..]),
        (HarnessId::Opencode, &["--log-level", "DEBUG"][..]),
    ] {
        let _reset = ResetLaunch;
        let rig = rig();
        rig.send_with(CHAT, rig.request(harness, "hold first"))
            .await;
        assert!(rig.core.sessions.turn_in_flight(CHAT));
        set_args(harness, args);
        rig.queue(CHAT, rig.request(harness, "while it is running"))
            .await;
        {
            let seen = rig.seen.lock().unwrap();
            assert_eq!(seen.runs.len(), 1, "{harness:?}: running turn was replaced");
            assert_eq!(seen.steers, ["while it is running"]);
            assert_eq!(seen.interruptions, 0, "{harness:?}: turn was interrupted");
        }
        rig.release();
        rig.wait_parked(CHAT).await;
        rig.queue(CHAT, rig.request(harness, "after the turn"))
            .await;
        let seen = rig.seen.lock().unwrap();
        assert_eq!(seen.runs.len(), 2, "{harness:?}: no new process");
        let next = &seen.runs[1].1;
        assert_eq!(next.harness, Some(harness));
        assert_eq!(next.prompt, "after the turn");
        assert_eq!(next.resume.as_deref(), Some("provider-session"));
        assert_eq!(seen.steers, ["while it is running"]);
    }
}
