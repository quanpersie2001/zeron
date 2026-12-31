use super::*;
use crate::{EngineCore, EngineProfile, HarnessRegistry, RunJournal};
use futures::{StreamExt, stream::BoxStream};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, Model, ReasoningLevel, RunRequest, SessionStatus};

fn host(dir: &Path) -> WorkspaceHost {
    WorkspaceHost::open(
        Arc::new(DocsStore::open(dir).unwrap()),
        WorkspaceHostConfig {
            device_id: "deletion-device".into(),
            device_name: "Deletion fixture".into(),
            platform: "macos".into(),
            org_id: "dev-org".into(),
            user_id: "dev-user".into(),
            edge: None,
            local_only: true,
        },
    )
    .unwrap()
}

fn core(dir: &Path) -> EngineCore {
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(HoldingHarness));
    let core = EngineCore::assemble_with_profile(
        EngineProfile::development(dir, "dev-org", "dev-user"),
        Arc::new(registry),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    core.sessions.set_ipc_port(27699);
    core
}

fn journal_dir(dir: &Path) -> std::path::PathBuf {
    dir.join("orgs/dev-org/dev-user/journals")
}

fn seed_completed(dir: &Path, chat_id: &str) -> std::path::PathBuf {
    RunJournal::open(journal_dir(dir))
        .unwrap()
        .append(
            chat_id,
            &AgentEvent::Done {
                status: DoneStatus::Completed,
                result: None,
                error: None,
                session_id: None,
            },
        )
        .unwrap();
    journal_dir(dir).join(format!("{chat_id}.jsonl"))
}

async fn wait_for(mut predicate: impl FnMut() -> bool) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !predicate() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("deletion cleanup did not settle");
}

fn apply_tombstone(workspace: &WorkspaceHost, chat_id: &str) {
    let mut doc = lock(&workspace.inner.reg);
    let seq = doc.cursor() + 1;
    assert!(doc.apply_rows(
        seq,
        vec![zeron_doc::RegistryRow {
            kind: zeron_doc::KIND_CHATS.into(),
            id: chat_id.into(),
            seq,
            deleted: true,
            del_hlc: Some(zeron_doc::encode_hlc(now_ms(), 0, "remote")),
            fields: Default::default(),
            clocks: Default::default(),
        }]
    ));
    drop(doc);
    assert!(
        workspace
            .inner
            .on_registry_event(Ok(zeron_sync::RegistryEvent::Applied))
    );
}

#[tokio::test]
async fn a_coalesced_delete_invalidates_an_equal_list_before_the_first_publish() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = host(dir.path());
    let mut chats = workspace.watch_chats();
    assert!(!chats.has_changed().unwrap());

    // There has not been a publication yet: `published` is still None.
    workspace
        .create_chat("coalesced", None, Some("deletion-device"), None, None)
        .unwrap();
    workspace.delete_chat("coalesced").unwrap();
    workspace.inner.publish();
    assert!(chats.has_changed().unwrap());
    assert!(chats.borrow_and_update().is_empty());
    workspace.inner.publish();
    assert!(
        !chats.has_changed().unwrap(),
        "an ordinary unchanged publish stays quiet"
    );
}

#[tokio::test]
async fn coalesced_local_deletions_clean_artifacts_created_after_the_boot_scan() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    core.workspace.inner.publish();
    // Let the follower settle before creating identities absent from its boot scan.
    tokio::task::yield_now().await;
    let before = core.workspace.watch_chats().borrow().clone();
    for delete_space in [false, true] {
        let id = if delete_space { "space-chat" } else { "chat" };
        core.workspace
            .create_space("space", &core.device_id, "/project", None, false)
            .unwrap();
        core.workspace
            .create_chat(id, Some("space"), None, None, None)
            .unwrap();
        let artifact = seed_completed(dir.path(), id);
        if delete_space {
            core.workspace.delete_space("space").unwrap();
        } else {
            core.workspace.delete_chat(id).unwrap();
        }
        core.workspace.inner.publish();
        assert_eq!(*core.workspace.watch_chats().borrow(), before);
        wait_for(|| !artifact.exists()).await;
    }
    core.shutdown().await;
}

#[tokio::test]
async fn an_unlisted_boot_artifact_is_cleaned_when_its_tombstone_arrives_later() {
    let dir = tempfile::tempdir().unwrap();
    let artifact = seed_completed(dir.path(), "remote");
    let core = core(dir.path());
    core.workspace.inner.publish();
    tokio::task::yield_now().await;
    assert!(artifact.exists(), "absence alone is not a tombstone");
    // Bypass the local deletion hint, as a synced tombstone does.
    apply_tombstone(&core.workspace, "remote");
    core.workspace.inner.publish();
    assert!(core.workspace.watch_chats().borrow().is_empty());
    wait_for(|| !artifact.exists()).await;
    core.shutdown().await;
}

#[tokio::test]
async fn a_completed_unlisted_runtime_is_a_cleanup_candidate_without_a_directory_rescan() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    core.workspace.inner.publish();
    tokio::task::yield_now().await;
    let artifact = seed_completed(dir.path(), "completed");
    core.sessions.seed_status("completed", SessionStatus::Idle);
    apply_tombstone(&core.workspace, "completed");
    core.workspace.inner.publish();
    wait_for(|| !artifact.exists()).await;
    core.shutdown().await;
}

struct HoldingHarness;

#[async_trait::async_trait]
impl Harness for HoldingHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Deletion fixture"
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> zeron_proto::SteeringMode {
        zeron_proto::SteeringMode::TurnBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(Vec::new())
    }
    async fn run(
        &self,
        _request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        Ok(futures::stream::once(async move {
            controls.interrupt.cancelled().await;
            Ok(AgentEvent::Done {
                status: DoneStatus::Interrupted,
                result: None,
                error: None,
                session_id: None,
            })
        })
        .boxed())
    }
}

#[tokio::test]
async fn an_equal_list_deletion_terminates_a_live_unlisted_writer_before_discarding() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(dir.path());
    core.workspace.inner.publish();
    let request = RunRequest {
        prompt: "hold".into(),
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: dir.path().to_string_lossy().into_owned(),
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
        mcp: None,
        extra_mcp: Vec::new(),
        system_instructions: None,
        disable_native_subagents: false,
    };
    core.sessions
        .dispatch("live", HarnessId::Mock, request, Some("opener".into()))
        .await
        .unwrap();
    assert!(core.sessions.has_run("live"));
    // Dispatch claims the row through note_message, but it has not been
    // published to the deletion follower before the synced tombstone arrives.
    assert!(core.workspace.chat("live").unwrap().is_some());
    assert!(core.workspace.watch_chats().borrow().is_empty());
    let opener = journal_dir(dir.path()).join("live.turn-opener");
    assert!(opener.exists());
    apply_tombstone(&core.workspace, "live");
    core.workspace.inner.publish();
    assert!(core.workspace.watch_chats().borrow().is_empty());
    // The watcher has not yielded, and recovery must preserve the live writer.
    assert_eq!(core.sessions.recover_stale().unwrap(), 0);
    assert!(core.sessions.has_run("live"));
    assert!(opener.exists());
    wait_for(|| !core.sessions.has_run("live") && !opener.exists()).await;
    core.shutdown().await;
}

#[tokio::test]
async fn deletion_evidence_is_bounded_and_drained_with_unsynced_work() {
    let dir = tempfile::tempdir().unwrap();
    let workspace = host(dir.path());
    workspace.mutate(|doc| doc.set_local_only(false));
    for n in 0..256 {
        workspace.create_chat(&format!("chat-{n}"), None, Some("deletion-device"), None, None).unwrap();
    }
    // Establish the follower's initial view while all creates remain unsynced.
    assert!(workspace.take_deleted_chat_candidates().is_empty());
    assert!(lock(&workspace.inner.reg).pending_ops_len() >= 256);
    for n in 0..16 {
        workspace.delete_chat(&format!("chat-{n}")).unwrap();
    }
    let mut deleted = workspace.take_deleted_chat_candidates();
    deleted.sort();
    let mut expected: Vec<_> = (0..16).map(|n| format!("chat-{n}")).collect();
    expected.sort();
    assert_eq!(deleted, expected);
    for n in 0..32 {
        workspace.rename_chat("chat-255", &format!("update-{n}")).unwrap();
        workspace.inner.publish();
        assert!(workspace.take_deleted_chat_candidates().is_empty(),
            "ordinary changes must not schedule historical tombstones again");
    }
    assert!(lock(&workspace.inner.reg).pending_ops_len() >= 256);
    // Remote tombstones still supply evidence without a local deletion hint.
    apply_tombstone(&workspace, "unlisted-remote");
    assert_eq!(workspace.take_deleted_chat_candidates(), ["unlisted-remote"]);
    assert!(workspace.take_deleted_chat_candidates().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_persisted_tombstone_cleans_a_boot_journal_without_a_list_change() {
    let dir = tempfile::tempdir().unwrap();
    {
        let core = core(dir.path());
        core.workspace.create_chat("boot-deleted", None, Some(&core.device_id), None, None).unwrap();
        core.workspace.delete_chat("boot-deleted").unwrap();
        core.shutdown().await;
    }
    let artifact = seed_completed(dir.path(), "boot-deleted");
    let core = core(dir.path());
    wait_for(|| !artifact.exists()).await;
    core.shutdown().await;
}
