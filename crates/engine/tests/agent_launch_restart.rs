use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls, TurnControl};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SteeringMode,
};

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct ResetLaunch;

impl Drop for ResetLaunch {
    fn drop(&mut self) {
        for id in [
            HarnessId::ClaudeCode,
            HarnessId::Codex,
            HarnessId::Pi,
            HarnessId::Fx,
            HarnessId::Devin,
            HarnessId::Opencode,
        ] {
            zeron_harness::agent_launch::set(
                id,
                zeron_harness::agent_launch::AgentLaunch::default(),
            );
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
    prewarms: Vec<(String, RunRequest)>,
    discarded: Vec<String>,
    runs: Vec<(String, RunRequest)>,
    steers: Vec<String>,
    interruptions: usize,
    turns: Vec<TurnControl>,
}

struct Agent {
    id: HarnessId,
    seen: Arc<Mutex<Seen>>,
    parked: Mutex<std::collections::HashMap<String, RunRequest>>,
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

fn launches_alike(a: &RunRequest, b: &RunRequest) -> bool {
    a.model == b.model
        && a.reasoning == b.reasoning
        && a.model_options == b.model_options
        && a.cwd == b.cwd
        && a.access == b.access
        && a.plan == b.plan
        && a.auto_approve == b.auto_approve
        && a.mcp == b.mcp
        && a.env == b.env
        && a.resume == b.resume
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
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        let turn = controls.turn.clone();
        seen.lock().unwrap().turns.push(turn.clone());
        tokio::spawn(async move {
            let send = |event: AgentEvent| {
                let tx = tx.clone();
                async move { tx.send(Ok(event)).await.is_ok() }
            };
            if !send(AgentEvent::SessionStarted {
                harness: id,
                model: "agent".into(),
                tools: vec![],
                cwd: request.cwd.clone(),
                session_id: "provider-session".into(),
                assistant_message_id: "a0".into(),
            })
            .await
            {
                return;
            }
            if !send(AgentEvent::TextDelta {
                text: format!("on it: {}", request.prompt),
            })
            .await
            {
                return;
            }
            let mut held = Vec::new();
            if request.prompt.contains("hold") {
                loop {
                    tokio::select! {
                        biased;
                        _ = controls.interrupt.cancelled() => {
                            seen.lock().unwrap().interruptions += 1;
                            let _ = send(AgentEvent::Done {
                                status: DoneStatus::Interrupted,
                                result: None,
                                error: None,
                                session_id: None,
                            }).await;
                            return;
                        }
                        changed = released.changed() => {
                            if changed.is_err() {
                                return;
                            }
                            break;
                        }
                        steer = controls.steering.recv() => {
                            let Some(steer) = steer else { return };
                            seen.lock().unwrap().steers.push(steer.prompt.clone());
                            held.push(steer.prompt);
                        }
                    }
                }
            }
            if request.prompt.contains("bgwork") {
                turn.set_background(1);
            }
            if !send(done()).await {
                return;
            }
            for prompt in held {
                if !send(AgentEvent::Steered {
                    assistant_message_id: None,
                    next_assistant_message_id: None,
                })
                .await
                    || !send(AgentEvent::TextDelta {
                        text: format!("on it: {prompt}"),
                    })
                    .await
                    || !send(done()).await
                {
                    return;
                }
            }
            loop {
                tokio::select! {
                    biased;
                    _ = controls.interrupt.cancelled() => {
                        seen.lock().unwrap().interruptions += 1;
                        let _ = send(AgentEvent::Done {
                            status: DoneStatus::Interrupted,
                            result: None,
                            error: None,
                            session_id: None,
                        }).await;
                        return;
                    }
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { return };
                        seen.lock().unwrap().steers.push(steer.prompt.clone());
                        if !send(AgentEvent::Steered {
                            assistant_message_id: None,
                            next_assistant_message_id: None,
                        }).await
                            || !send(AgentEvent::TextDelta {
                                text: format!("on it: {}", steer.prompt),
                            }).await
                            || !send(done()).await
                        {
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
    async fn prewarm(&self, key: &str, request: RunRequest) -> Result<(), HarnessError> {
        self.seen
            .lock()
            .unwrap()
            .prewarms
            .push((key.to_owned(), request.clone()));
        self.parked.lock().unwrap().insert(key.to_owned(), request);
        Ok(())
    }
    async fn run_warm(
        &self,
        key: &str,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let parked = self.parked.lock().unwrap().remove(key);
        match parked {
            Some(warm) if launches_alike(&warm, &request) => {
                self.seen
                    .lock()
                    .unwrap()
                    .runs
                    .push((key.to_owned(), request.clone()));
                Ok(self.process(request, controls))
            }
            Some(_) => {
                self.seen.lock().unwrap().discarded.push(key.to_owned());
                self.run(request, controls).await
            }
            None => self.run(request, controls).await,
        }
    }
    async fn discard_warm(&self, key: &str) {
        if self.parked.lock().unwrap().remove(key).is_some() {
            self.seen.lock().unwrap().discarded.push(key.to_owned());
        }
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if self.id == HarnessId::Codex && request.prompt == "change while starting" {
            set_args(HarnessId::Codex, &["--changed-while-starting"]);
        }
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

fn ask(cwd: &str) -> RunRequest {
    RunRequest {
        prompt: String::new(),
        harness: Some(HarnessId::Codex),
        model: Some("gpt-5.4".into()),
        reasoning: None,
        model_options: Default::default(),
        cwd: cwd.into(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: Default::default(),
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        extra_mcp: vec![],
        env: Default::default(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

struct Rig {
    core: EngineCore,
    seen: Arc<Mutex<Seen>>,
    project: tempfile::TempDir,
    _data: tempfile::TempDir,
    release: tokio::sync::watch::Sender<u64>,
}

fn assemble(
    data: &std::path::Path,
    seen: &Arc<Mutex<Seen>>,
    release: &tokio::sync::watch::Sender<u64>,
) -> EngineCore {
    let registry = HarnessRegistry::new();
    for id in [
        HarnessId::Mock,
        HarnessId::Pi,
        HarnessId::ClaudeCode,
        HarnessId::Codex,
        HarnessId::Fx,
        HarnessId::Devin,
        HarnessId::Opencode,
    ] {
        registry.register(Arc::new(Agent {
            id,
            seen: seen.clone(),
            parked: Mutex::default(),
            release: release.clone(),
        }));
    }
    let core = EngineCore::assemble(data, Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    core.sessions.set_no_ipc_port();
    core
}

fn rig() -> Rig {
    let data = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let seen = Arc::new(Mutex::new(Seen::default()));
    let (release, _) = tokio::sync::watch::channel(0u64);
    let core = assemble(data.path(), &seen, &release);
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
    fn cwd(&self) -> String {
        self.project.path().to_string_lossy().into_owned()
    }

    async fn rpc(&self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let client = zeron_rpc::memory_client(self.core.rpc_service());
        client.call(method, params).await.expect(method)
    }

    async fn warm(&self, chat: &str, request: RunRequest) -> serde_json::Value {
        let mut request = serde_json::to_value(request).unwrap();
        if request["harness"].is_null() {
            request["harness"] = serde_json::to_value(HarnessId::Codex).unwrap();
        }
        self.rpc(
            "WarmStart",
            serde_json::json!({ "chatId": chat, "request": request, "typed": true }),
        )
        .await
    }

    async fn queue(&self, chat: &str, request: RunRequest) {
        let prompt = request.prompt.clone();
        let request = serde_json::to_value(request).unwrap();
        self.rpc(
            "QueueCommand",
            serde_json::json!({ "chatId": chat, "command": { "kind": "run", "messageId": format!("m-{}", prompt.len()), "request": request } }),
        )
        .await;
        wait_for(&format!("the provider saw {prompt:?}"), || {
            let seen = self.seen.lock().unwrap();
            seen.runs.iter().any(|(_, r)| r.prompt == prompt)
                || seen.steers.iter().any(|p| p == &prompt)
        })
        .await;
    }

    async fn steer(&self, chat: &str, prompt: &str) {
        self.rpc(
            "QueueCommand",
            serde_json::json!({ "chatId": chat, "command": { "kind": "steer", "prompt": prompt, "messageId": format!("steer-{}", prompt.len()) } }),
        )
        .await;
        wait_for(&format!("the provider saw {prompt:?}"), || {
            let seen = self.seen.lock().unwrap();
            seen.runs.iter().any(|(_, r)| r.prompt == prompt)
                || seen.steers.iter().any(|p| p == prompt)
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

    async fn send(&self, chat: &str, prompt: &str) {
        let mut request = ask(&self.cwd());
        request.prompt = prompt.into();
        self.send_with(chat, request).await;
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
    let mut request = ask(&rig.cwd());
    assert_eq!(rig.warm(CHAT, request.clone()).await["outcome"], "started");
    set_args(HarnessId::Codex, &["--launch-change"]);
    request.prompt = "after the launch change".into();
    rig.send_with(CHAT, request).await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.discarded, vec![seen.prewarms[0].0.clone()]);
    assert_eq!(seen.runs[0].0, "", "a runtime of its own");
}

#[tokio::test]
async fn an_idle_chat_starts_a_new_process_that_resumes_the_same_session() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send(CHAT, "first").await;
    rig.wait_parked(CHAT).await;
    set_args(HarnessId::Codex, &["--launch-change"]);
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "after the launch change".into();
        request
    })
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
async fn a_steer_after_a_change_starts_a_new_process_that_resumes_the_same_session() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send(CHAT, "first").await;
    rig.wait_parked(CHAT).await;
    set_args(HarnessId::Codex, &["--launch-change"]);
    rig.steer(CHAT, "after the launch change").await;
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
async fn a_change_while_starting_replaces_the_process_after_settings_are_restored() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send(CHAT, "change while starting").await;
    rig.wait_parked(CHAT).await;
    zeron_harness::agent_launch::set(
        HarnessId::Codex,
        zeron_harness::agent_launch::AgentLaunch::default(),
    );
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "after the start race".into();
        request
    })
    .await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "the uncertain process is replaced");
    assert_eq!(seen.runs[1].1.prompt, "after the start race");
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
    assert!(
        !seen
            .steers
            .iter()
            .any(|prompt| prompt == "after the start race")
    );
}

#[tokio::test]
async fn a_change_during_a_turn_waits_and_applies_on_the_message_after() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send(CHAT, "hold first").await;
    assert!(rig.core.sessions.turn_in_flight(CHAT));
    set_args(HarnessId::Codex, &["--launch-change"]);
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "while it is running".into();
        request
    })
    .await;
    {
        let seen = rig.seen.lock().unwrap();
        assert_eq!(seen.runs.len(), 1, "the running process is not replaced");
        assert_eq!(seen.steers, vec!["while it is running".to_string()]);
        assert_eq!(seen.interruptions, 0, "the running turn is not interrupted");
    }
    rig.release();
    rig.wait_parked(CHAT).await;
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "after the turn".into();
        request
    })
    .await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "the message after starts a new process");
    assert_eq!(seen.runs[1].1.prompt, "after the turn");
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
    assert!(!seen.steers.iter().any(|prompt| prompt == "after the turn"));
}

#[tokio::test]
async fn background_work_defers_replacement_until_the_message_after_it_ends() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send(CHAT, "bgwork first").await;
    rig.wait_parked(CHAT).await;
    assert!(rig.core.sessions.holds_background_work(CHAT));
    set_args(HarnessId::Codex, &["--launch-change"]);
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "while the work runs".into();
        request
    })
    .await;
    rig.wait_parked(CHAT).await;
    {
        let seen = rig.seen.lock().unwrap();
        assert_eq!(
            seen.runs.len(),
            1,
            "the process holding background work stays"
        );
        assert_eq!(seen.steers, vec!["while the work runs".to_string()]);
        assert_eq!(
            seen.interruptions, 0,
            "the parked process is not interrupted"
        );
    }
    let turn = rig.seen.lock().unwrap().turns[0].clone();
    turn.set_background(0);
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "after the work ends".into();
        request
    })
    .await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "the message after starts a new process");
    assert_eq!(seen.runs[1].1.prompt, "after the work ends");
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
    assert!(
        !seen
            .steers
            .iter()
            .any(|prompt| prompt == "after the work ends")
    );
}

#[tokio::test]
async fn changing_a_different_agents_settings_replaces_nothing() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    rig.send(CHAT, "first").await;
    rig.wait_parked(CHAT).await;
    set_args(HarnessId::ClaudeCode, &["--someone-else"]);
    rig.queue(CHAT, {
        let mut request = ask(&rig.cwd());
        request.prompt = "still the same process".into();
        request
    })
    .await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 1, "no new process starts");
    assert_eq!(seen.steers, vec!["still the same process".to_string()]);
}

#[tokio::test]
async fn an_idle_fx_chat_starts_a_new_process_after_its_env_changes() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    let fx = |prompt: &str| {
        let mut request = ask(&rig.cwd());
        request.harness = Some(HarnessId::Fx);
        request.model = None;
        request.prompt = prompt.into();
        request
    };
    rig.send_with(CHAT, fx("first")).await;
    rig.wait_parked(CHAT).await;
    zeron_harness::agent_launch::set(
        HarnessId::Fx,
        zeron_harness::agent_launch::AgentLaunch {
            env: std::collections::BTreeMap::from([("FX_TEST".into(), "changed".into())]),
            ..Default::default()
        },
    );
    rig.queue(CHAT, fx("after the env change")).await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "a new process starts");
    assert_eq!(seen.runs[1].1.harness, Some(HarnessId::Fx));
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
}

#[tokio::test]
async fn an_idle_devin_chat_starts_a_new_process_after_its_env_changes() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    let devin = |prompt: &str| {
        let mut request = ask(&rig.cwd());
        request.harness = Some(HarnessId::Devin);
        request.model = None;
        request.prompt = prompt.into();
        request
    };
    rig.send_with(CHAT, devin("first")).await;
    rig.wait_parked(CHAT).await;
    zeron_harness::agent_launch::set(
        HarnessId::Devin,
        zeron_harness::agent_launch::AgentLaunch {
            env: std::collections::BTreeMap::from([("DEVIN_TEST".into(), "changed".into())]),
            ..Default::default()
        },
    );
    rig.queue(CHAT, devin("after the env change")).await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "a new process starts");
    assert_eq!(seen.runs[1].1.harness, Some(HarnessId::Devin));
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
}

#[tokio::test]
async fn an_opencode_server_is_replaced_after_its_settings_change_but_never_mid_turn() {
    let _serial = SERIAL.lock().await;
    let _reset = ResetLaunch;
    let rig = rig();
    let opencode = |prompt: &str| {
        let mut request = ask(&rig.cwd());
        request.harness = Some(HarnessId::Opencode);
        request.model = None;
        request.prompt = prompt.into();
        request
    };
    rig.send_with(CHAT, opencode("hold first")).await;
    assert!(rig.core.sessions.turn_in_flight(CHAT));
    set_args(HarnessId::Opencode, &["--log-level", "DEBUG"]);
    rig.queue(CHAT, opencode("while it is running")).await;
    {
        let seen = rig.seen.lock().unwrap();
        assert_eq!(seen.runs.len(), 1, "the running server is not replaced");
        assert_eq!(seen.steers, vec!["while it is running".to_string()]);
        assert_eq!(seen.interruptions, 0, "the running turn is not interrupted");
    }
    rig.release();
    rig.wait_parked(CHAT).await;
    rig.queue(CHAT, opencode("after the turn")).await;
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.runs.len(), 2, "the next message starts a new server");
    assert_eq!(seen.runs[1].1.harness, Some(HarnessId::Opencode));
    assert_eq!(seen.runs[1].1.resume.as_deref(), Some("provider-session"));
}
