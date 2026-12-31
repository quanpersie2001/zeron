use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const CHAT: &str = "steer-history";
type Launch = (RunRequest, RunControls, mpsc::UnboundedSender<AgentEvent>);

struct HistoryHarness {
    launches: mpsc::UnboundedSender<Launch>,
    fail_once: AtomicBool,
    fail_gate: Arc<tokio::sync::Semaphore>,
}

#[async_trait::async_trait]
impl Harness for HistoryHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Codex
    }
    fn display_name(&self) -> &str {
        "Steer history fixture"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn stops_turn_in_place(&self) -> bool {
        true
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        let mut comparable = live.clone();
        comparable.model = next.model.clone();
        self.same_runtime(&comparable, next)
    }
    fn steering_mode(&self) -> zeron_proto::SteeringMode {
        zeron_proto::SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[zeron_proto::ReasoningLevel] {
        &[]
    }
    async fn models(&self) -> Result<Vec<zeron_proto::Model>, zeron_harness::HarnessError> {
        Ok(Vec::new())
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<
        futures::stream::BoxStream<'static, Result<AgentEvent, zeron_harness::HarnessError>>,
        zeron_harness::HarnessError,
    > {
        controls.turn.enable_generation_scoped_stop();
        let interrupt = controls.interrupt.clone();
        let (tx, mut rx) = mpsc::unbounded_channel();
        self.launches.send((request, controls, tx)).unwrap();
        if self.fail_once.swap(false, Ordering::SeqCst) {
            self.fail_gate.acquire().await.unwrap().forget();
            return Err(zeron_harness::HarnessError::Io(std::io::Error::from(
                std::io::ErrorKind::ResourceBusy,
            )));
        }
        Ok(
            futures::stream::poll_fn(move |cx| rx.poll_recv(cx).map(|event| event.map(Ok)))
                .take_until(async move { interrupt.cancelled().await })
                .boxed(),
        )
    }
}

struct Rig {
    core: crate::EngineCore,
    launches: mpsc::UnboundedReceiver<Launch>,
    fail_gate: Arc<tokio::sync::Semaphore>,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(fail_once: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (tx, launches) = mpsc::unbounded_channel();
        let fail_gate = Arc::new(tokio::sync::Semaphore::new(0));
        let registry = HarnessRegistry::new();
        registry.register(Arc::new(HistoryHarness {
            launches: tx,
            fail_once: AtomicBool::new(fail_once),
            fail_gate: fail_gate.clone(),
        }));
        let core =
            crate::EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Codex, None)
                .unwrap();
        let handle = core.doc_host.open(CHAT).unwrap();
        handle
            .write_user_message("prior", "Remember PINEAPPLE", 1)
            .unwrap();
        handle
            .doc()
            .push_message(&SessionMessageEntry {
                id: "seam".into(),
                role: MessageRole::System,
                parts: vec![MessagePart::Fork {
                    id: "fork".into(),
                    source_chat_id: "main".into(),
                    source_title: "Main".into(),
                    fork_kind: Some(zeron_doc::ForkKind::Branch),
                    through_entry_id: None,
                    running_request: None,
                }],
                created_at: 2,
                device_id: core.device_id.clone(),
                status: Some(MessageStatus::Complete),
                duration_ms: None,
                turn: None,
                context_omitted: None,
                continuation_of: None,
            })
            .unwrap();
        Self {
            core,
            launches,
            fail_gate,
            _dir: dir,
        }
    }

    fn request(prompt: &str) -> RunRequest {
        RunRequest {
            mcp: None,
            prompt: prompt.into(),
            harness: Some(HarnessId::Codex),
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: "/tmp".into(),
            sandbox: zeron_proto::SandboxLevel::WorkspaceWrite,
            auto_approve: true,
            access: Default::default(),
            plan: false,
            code_mode: false,
            zeron_mcp_only: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            extra_mcp: Vec::new(),
            system_instructions: None,
            disable_native_subagents: false,
        }
    }

    async fn launch(&mut self, prompt: &str) -> Launch {
        self.core
            .sessions
            .dispatch(
                CHAT,
                HarnessId::Codex,
                Self::request(prompt),
                Some("opener".into()),
            )
            .await
            .unwrap();
        self.next_launch().await
    }

    async fn next_launch(&mut self) -> Launch {
        tokio::time::timeout(Duration::from_secs(5), self.launches.recv())
            .await
            .unwrap()
            .unwrap()
    }

    async fn steer(&self, prompt: &str, id: &str) {
        assert_eq!(
            self.core
                .sessions
                .steer(CHAT, prompt, Some(id.into()))
                .await
                .unwrap(),
            SteerOutcome::Accepted
        );
    }

    async fn dispatch(&self, prompt: &str, id: &str) {
        self.core
            .sessions
            .dispatch(
                CHAT,
                HarnessId::Codex,
                Self::request(prompt),
                Some(id.into()),
            )
            .await
            .unwrap();
    }

    fn previous_receipt(&self) {
        self.core
            .doc_host
            .open(CHAT)
            .unwrap()
            .doc()
            .set_fork_history_session("previous")
            .unwrap();
        self.core.sessions.inner.remember_harness_session(
            CHAT,
            "previous",
            "/tmp",
            HarnessId::Codex,
        );
    }
}

fn started() -> AgentEvent {
    started_in("current")
}

fn started_in(session: &str) -> AgentEvent {
    AgentEvent::SessionStarted {
        harness: HarnessId::Codex,
        model: "fixture".into(),
        tools: Vec::new(),
        cwd: "/tmp".into(),
        session_id: session.into(),
        assistant_message_id: "a1".into(),
    }
}

fn done(status: DoneStatus) -> AgentEvent {
    AgentEvent::Done {
        status,
        result: None,
        error: None,
        session_id: Some("current".into()),
    }
}

async fn wait_for(mut predicate: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !predicate() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn run_commands_preserve_delayed_timestamps_and_cap_future_timestamps() {
    use zeron_doc::{SessionCommandEntry, SessionCommandPayload, SessionCommandStatus};

    for offset in [-60_000, 60_000] {
        let mut rig = Rig::new(false);
        let handle = rig.core.doc_host.open(CHAT).unwrap();
        let send = |id: &str| {
            let before = now_ms();
            let issued_at = before + offset;
            handle
                .doc()
                .queue_command(&SessionCommandEntry {
                    id: format!("cmd-{id}"),
                    payload: SessionCommandPayload::Run {
                        request: Rig::request("real send"),
                        message_id: id.into(),
                    },
                    issued_by: "viewer".into(),
                    issued_at,
                    based_on: None,
                    expires_at: None,
                    status: SessionCommandStatus::Pending,
                    resolution: None,
                })
                .unwrap();
            (before, issued_at)
        };
        let assert_timestamp = |id: &str, before: i64, issued_at: i64| {
            let entries = handle.doc().read_entries().unwrap();
            let mut users = entries
                .iter()
                .filter(|e| e.id == id && e.role == MessageRole::User);
            let created_at = users.next().expect("Run published its user").created_at;
            assert!(users.next().is_none(), "Run published the same user twice");
            if offset < 0 {
                assert_eq!(created_at, issued_at, "{id}");
            } else {
                assert!(
                    (before..=now_ms()).contains(&created_at) && created_at < issued_at,
                    "{id}: future timestamp {issued_at} was not capped to host time: {created_at}"
                );
            }
        };

        let (before, issued_at) = send("cold");
        rig.core.doc_host.drain_commands(&handle).await;
        assert_timestamp("cold", before, issued_at);
        let (_, mut controls, feed) = rig.next_launch().await;
        feed.send(started()).unwrap();
        feed.send(done(DoneStatus::Completed)).unwrap();
        wait_for(|| !rig.core.sessions.turn_in_flight(CHAT)).await;

        let (before, issued_at) = send("warm");
        rig.core.doc_host.drain_commands(&handle).await;
        assert_timestamp("warm", before, issued_at);
        let steered = tokio::time::timeout(Duration::from_secs(5), controls.steering.recv())
            .await
            .unwrap()
            .expect("warm Run used the parked harness");
        assert_eq!(steered.message_id.as_deref(), Some("warm"));
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn steer_commands_after_done_preserve_delayed_timestamps_and_cap_future_timestamps() {
    use zeron_doc::{SessionCommandEntry, SessionCommandPayload, SessionCommandStatus};

    for offset in [-60_000, 60_000] {
        let mut rig = Rig::new(false);
        let (_, _controls, feed) = rig.launch("original turn").await;
        feed.send(started()).unwrap();
        feed.send(done(DoneStatus::Completed)).unwrap();
        wait_for(|| !rig.core.sessions.turn_in_flight(CHAT)).await;
        drop(feed);
        wait_for(|| !lock(&rig.core.sessions.inner.runs).contains_key(CHAT)).await;

        let handle = rig.core.doc_host.open(CHAT).unwrap();
        let before = now_ms();
        let issued_at = before + offset;
        handle
            .doc()
            .queue_command(&SessionCommandEntry {
                id: "cmd-after-done".into(),
                payload: SessionCommandPayload::Steer {
                    prompt: "fresh turn after Done".into(),
                    message_id: Some("after-done".into()),
                },
                issued_by: "viewer".into(),
                issued_at,
                based_on: None,
                expires_at: None,
                status: SessionCommandStatus::Pending,
                resolution: None,
            })
            .unwrap();
        rig.core.doc_host.drain_commands(&handle).await;
        let after = now_ms();
        let command = handle
            .doc()
            .read_commands()
            .unwrap()
            .into_iter()
            .find(|command| command.id == "cmd-after-done")
            .unwrap();
        assert_eq!(command.status, SessionCommandStatus::Applied);
        assert_eq!(command.resolution.as_deref(), Some("queued as new turn"));

        let entries = handle.doc().read_entries().unwrap();
        let mut users = entries
            .iter()
            .filter(|entry| entry.id == "after-done" && entry.role == MessageRole::User);
        let user = users.next().expect("fallback published its user");
        assert!(
            users.next().is_none(),
            "fallback published the same user twice"
        );
        if offset < 0 {
            assert_eq!(user.created_at, issued_at);
        } else {
            assert!(
                (before..=after).contains(&user.created_at) && user.created_at < issued_at,
                "future timestamp {issued_at} was not capped to host time: {}",
                user.created_at
            );
        }
        let (request, _controls, _feed) = rig.next_launch().await;
        assert!(
            request.prompt.ends_with("fresh turn after Done"),
            "{}",
            request.prompt
        );
        rig.core.shutdown().await;
    }
}

#[tokio::test]
async fn canceled_capacity_waiter_leaves_history_for_first_enqueued_dispatch() {
    let mut rig = Rig::new(false);
    let (_, mut controls, feed) = rig.launch("/status").await;
    let (tx, history) = {
        let runs = lock(&rig.core.sessions.inner.runs);
        let run = runs.get(CHAT).unwrap();
        (run.steer_tx.clone(), run.fork_history_sent.clone())
    };
    let capacity = tx.reserve_many(32).await.unwrap();
    let mut blocked = Box::pin(rig.core.sessions.steer(
        CHAT,
        "canceled waiter",
        Some("canceled".into()),
    ));
    assert!(futures::poll!(&mut blocked).is_pending());
    assert!(
        !history.load(Ordering::Acquire),
        "a capacity waiter cannot own history before sending"
    );
    let mut dispatched = Box::pin(rig.dispatch("first actual send", "first"));
    assert!(futures::poll!(&mut dispatched).is_pending());
    drop(blocked);
    drop(capacity);
    dispatched.await;
    rig.steer("second actual send", "second").await;
    feed.send(started()).unwrap();
    let first = controls.steering.recv().await.unwrap();
    let second = controls.steering.recv().await.unwrap();
    assert_eq!(first.message_id.as_deref(), Some("first"));
    assert!(first.prompt.contains("PINEAPPLE"), "{}", first.prompt);
    assert_eq!(second.message_id.as_deref(), Some("second"));
    assert!(
        !second.prompt.contains("<conversation>"),
        "{}",
        second.prompt
    );
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    assert!(
        !handle
            .doc()
            .read_entries()
            .unwrap()
            .iter()
            .any(|entry| entry.id == "canceled")
    );
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn immediate_steers_wait_for_the_native_openers_actual_session() {
    for dispatch in [false, true] {
        for replaced in [false, true] {
            for done_only in [false, true] {
                let mut rig = Rig::new(false);
                rig.previous_receipt();
                let (request, mut controls, feed) = rig.launch("/status").await;
                assert_eq!(request.resume.as_deref(), Some("previous"));
                if dispatch {
                    rig.dispatch("continue here", "next").await;
                } else {
                    rig.steer("continue here", "next").await;
                }
                rig.steer("then this", "last").await;
                assert!(controls.steering.try_recv().is_err(), "identity is still unknown");
                let session = if replaced { "replacement" } else { "previous" };
                feed.send(if done_only {
                    AgentEvent::Done {
                        status: DoneStatus::Completed,
                        result: None,
                        error: None,
                        session_id: Some(session.into()),
                    }
                } else {
                    started_in(session)
                }).unwrap();
                for (id, prompt) in [("next", "continue here"), ("last", "then this")] {
                    let next = tokio::time::timeout(Duration::from_secs(5), controls.steering.recv())
                        .await.unwrap().unwrap();
                    assert_eq!(next.message_id.as_deref(), Some(id));
                    assert_eq!(next.prompt.contains("PINEAPPLE"), replaced && id == "next", "{}", next.prompt);
                    assert!(next.prompt.ends_with(prompt), "{}", next.prompt);
                }
                rig.core.sessions.shutdown().await;
            }
        }
    }
}

#[tokio::test]
async fn preserved_post_stop_steer_carries_history_of_canceled_owner() {
    let mut rig = Rig::new(false);
    let (_, mut controls, feed) = rig.launch("/status").await;
    feed.send(started()).unwrap();
    wait_for(|| {
        lock(&rig.core.sessions.inner.runs)
            .get(CHAT)
            .is_some_and(|run| {
                lock(&run.routed_steers).provider_session.as_deref() == Some("current")
            })
    })
    .await;
    feed.send(done(DoneStatus::Completed)).unwrap();
    wait_for(|| !rig.core.sessions.turn_in_flight(CHAT)).await;
    rig.steer("will be stopped", "canceled-owner").await;
    let sessions = rig.core.sessions.clone();
    let stopping = tokio::spawn(async move { sessions.stop_turn(CHAT).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(5), controls.turn.stop_requested_for())
        .await
        .unwrap();
    rig.dispatch("preserved request", "preserved").await;
    let canceled = controls.steering.recv().await.unwrap();
    let preserved = controls.steering.recv().await.unwrap();
    assert!(canceled.prompt.contains("PINEAPPLE"), "{}", canceled.prompt);
    assert!(
        preserved.prompt.contains("PINEAPPLE"),
        "{}",
        preserved.prompt
    );
    assert_eq!(preserved.message_id.as_deref(), Some("preserved"));
    feed.send(done(DoneStatus::Interrupted)).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), stopping)
            .await
            .unwrap()
            .unwrap()
    );
    rig.steer("same preserved turn", "third").await;
    let third = controls.steering.recv().await.unwrap();
    assert!(!third.prompt.contains("<conversation>"), "{}", third.prompt);
    {
        let runs = lock(&rig.core.sessions.inner.runs);
        let pending = lock(&runs.get(CHAT).unwrap().routed_steers);
        assert_eq!(pending.entries.front().unwrap().message_id, "preserved");
        assert!(pending.entries.front().unwrap().fork_history);
    }
    rig.core.sessions.shutdown().await;
}

async fn retry_preserves_steers(transient_launch_failure: bool, revived: bool) {
    let mut rig = Rig::new(transient_launch_failure);
    if !transient_launch_failure {
        rig.previous_receipt();
    }
    if revived {
        lock(&rig.core.sessions.inner.revivals).insert(CHAT.into(), Revival {
            message_id: "opener".into(),
            continuation: None,
            accepted_users: Vec::new(),
            pending_steers: Vec::new(),
        });
    }
    let (_, _failed_controls, feed) = rig.launch("original request").await;
    rig.steer("accepted first", "first").await;
    rig.dispatch("accepted second", "second").await;
    if transient_launch_failure {
        rig.fail_gate.add_permits(1);
    } else {
        feed.send(AgentEvent::Done {
            status: DoneStatus::Errored,
            result: None,
            error: Some("stream failed before startup".into()),
            session_id: None,
        })
        .unwrap();
    }
    let (retry, mut controls, _feed) = rig.next_launch().await;
    assert!(
        retry.prompt.ends_with("original request"),
        "{}",
        retry.prompt
    );
    rig.steer("newer send", "third").await;
    for (id, prompt) in [("first", "accepted first"), ("second", "accepted second"), ("third", "newer send")] {
        let message = tokio::time::timeout(Duration::from_secs(5), controls.steering.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(message.message_id.as_deref(), Some(id));
        assert!(message.prompt.ends_with(prompt), "{}", message.prompt);
    }
    let entries = rig
        .core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_entries()
        .unwrap();
    for id in ["opener", "first", "second", "third"] {
        assert_eq!(
            entries.iter().filter(|entry| entry.id == id).count(),
            1,
            "duplicate user message {id}"
        );
    }
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn transient_launch_retry_preserves_accepted_steers() {
    for revived in [false, true] {
        retry_preserves_steers(true, revived).await;
    }
}

#[tokio::test]
async fn pre_session_stream_retry_preserves_accepted_steers() {
    for revived in [false, true] {
        retry_preserves_steers(false, revived).await;
    }
}

#[tokio::test]
async fn native_start_retry_preserves_steers_waiting_for_session_identity() {
    let mut rig = Rig::new(true);
    rig.previous_receipt();
    let (_, mut failed_controls, _failed_feed) = rig.launch("/status").await;
    rig.steer("accepted first", "first").await;
    rig.dispatch("accepted second", "second").await;
    assert!(failed_controls.steering.try_recv().is_err());
    rig.fail_gate.add_permits(1);
    let (_, mut controls, feed) = rig.next_launch().await;
    rig.steer("newer send", "third").await;
    assert!(controls.steering.try_recv().is_err());
    feed.send(started_in("replacement")).unwrap();
    for id in ["first", "second", "third"] {
        let message = tokio::time::timeout(Duration::from_secs(5), controls.steering.recv())
            .await.unwrap().unwrap();
        assert_eq!(message.message_id.as_deref(), Some(id));
        assert_eq!(message.prompt.contains("PINEAPPLE"), id == "first", "{}", message.prompt);
    }
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn retry_keeps_steer_attachments_and_in_place_configuration() {
    let mut rig = Rig::new(true);
    let (_, _failed_controls, _failed_feed) = rig.launch("original request").await;
    assert_eq!(rig.core.sessions.steer_with(
        CHAT, "first attachment", vec!["first.png".into()], Some("first".into()), now_ms(),
    ).await.unwrap(), SteerOutcome::Accepted);
    let mut request = Rig::request("change model");
    request.model = Some("next-model".into());
    request.attachments = vec!["second.png".into()];
    rig.core.sessions.dispatch(CHAT, HarnessId::Codex, request, Some("second".into()))
        .await.unwrap();
    rig.fail_gate.add_permits(1);
    let (_, mut controls, _feed) = rig.next_launch().await;
    let first = controls.steering.recv().await.unwrap();
    assert_eq!(first.message_id.as_deref(), Some("first"));
    assert_eq!(first.attachments, ["first.png"]);
    assert!(first.config.is_none());
    let second = controls.steering.recv().await.unwrap();
    assert_eq!(second.message_id.as_deref(), Some("second"));
    assert_eq!(second.attachments, ["second.png"]);
    assert_eq!(second.config.unwrap().model.as_deref(), Some("next-model"));
    assert_eq!(rig.core.sessions.last_request(CHAT).unwrap().model.as_deref(), Some("next-model"));
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn startup_retry_can_requeue_more_than_one_mailbox_of_unconfirmed_steers() {
    let mut rig = Rig::new(true);
    let (_, mut failed_controls, _failed_feed) = rig.launch("original request").await;
    // Drivers can drain their mailbox before the engine receives any Steered
    // acknowledgements, so the accepted ledger can exceed channel capacity.
    for batch in 0..2 {
        for ix in batch * 24..(batch + 1) * 24 {
            rig.steer(&format!("send {ix}"), &format!("steer-{ix}")).await;
        }
        for _ in 0..24 {
            failed_controls.steering.recv().await.unwrap();
        }
    }
    rig.fail_gate.add_permits(1);
    let (_, mut controls, _feed) = rig.next_launch().await;
    for ix in 0..48 {
        let message = tokio::time::timeout(Duration::from_secs(5), controls.steering.recv())
            .await.unwrap().unwrap();
        assert_eq!(message.message_id.as_deref(), Some(format!("steer-{ix}").as_str()));
        assert_eq!(message.prompt, format!("send {ix}"));
    }
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn empty_session_events_preserve_the_last_valid_runtime_identity() {
    let mut rig = Rig::new(false);
    rig.previous_receipt();
    let (_, mut controls, feed) = rig.launch("/status").await;
    feed.send(started_in("previous")).unwrap();
    feed.send(started_in("")).unwrap();
    feed.send(AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some(String::new()),
    }).unwrap();
    wait_for(|| !rig.core.sessions.turn_in_flight(CHAT)).await;
    {
        let runs = lock(&rig.core.sessions.inner.runs);
        assert_eq!(lock(&runs.get(CHAT).unwrap().routed_steers).provider_session.as_deref(), Some("previous"));
    }
    rig.steer("already has history", "next").await;
    let message = controls.steering.recv().await.unwrap();
    assert_eq!(message.prompt, "already has history");
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn revived_start_retry_still_yields_to_an_unrelated_new_message() {
    let mut rig = Rig::new(false);
    let handle = rig.core.doc_host.open(CHAT).unwrap();
    handle.write_user_message("opener", "original request", now_ms()).unwrap();
    handle.write_user_message("first", "accepted first", now_ms()).unwrap();
    handle.write_user_message("unrelated", "a newer request", now_ms()).unwrap();
    lock(&rig.core.sessions.inner.revivals).insert(CHAT.into(), Revival {
        message_id: "opener".into(),
        continuation: None,
        accepted_users: Vec::new(),
        pending_steers: Vec::new(),
    });
    // This entry was never accepted by the dying run and must supersede revival.
    rig.core.sessions.retry_with_steers(
        CHAT, HarnessId::Codex, Rig::request("original request"), "opener".into(),
        false, 1, rig.core.sessions.inner.user_stop_count(CHAT),
        vec![RoutedSteer {
            prompt: "accepted first".into(),
            message_id: "first".into(),
            fork_history: false,
            after_stop: false,
            request: Some(Box::new(Rig::request("accepted first"))),
            turn_gen: 1,
        }],
    ).await.unwrap();
    assert!(!rig.core.sessions.has_run(CHAT));
    assert!(!rig.core.sessions.reviving(CHAT));
    assert!(rig.launches.try_recv().is_err());
    rig.core.sessions.shutdown().await;
}
