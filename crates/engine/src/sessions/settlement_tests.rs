use super::*;
use std::time::Duration;
use zeron_doc::{MessageRole, MessageStatus, SessionMessageEntry};

fn entry(id: &str, role: MessageRole) -> SessionMessageEntry {
    let status = (role == MessageRole::Assistant).then_some(MessageStatus::Streaming);
    SessionMessageEntry {
        id: id.into(),
        role,
        parts: vec![MessagePart::Text {
            id: format!("{id}-text"),
            text: id.into(),
        }],
        created_at: now_ms(),
        device_id: "host".into(),
        status,
        continuation_of: None,
        duration_ms: None,
        turn: None,
        context_omitted: None,
    }
}

fn loaded(store: &zeron_sync::DocsStore) -> SessionDoc {
    let raw = loro::LoroDoc::new();
    raw.import(&store.load_snapshot("chat").unwrap().unwrap())
        .unwrap();
    SessionDoc::from_doc(raw)
}

// Current-thread runtime keeps the debounce worker from racing the explicit,
// gated production settlement save on the other thread.
async fn gated_settlement(promote: Option<&'static str>, fail_save: bool) {
    let dir = tempfile::tempdir().unwrap();
    let journal = Arc::new(RunJournal::open(dir.path().join("journal")).unwrap());
    let store = Arc::new(zeron_sync::DocsStore::open(dir.path().join("docs")).unwrap());
    let sessions = SessionsEngine::new(
        "host".into(),
        journal.clone(),
        Arc::new(HarnessRegistry::new()),
    );
    let host = DocHost::new(
        store.clone(),
        crate::doc_host::DocHostConfig {
            device_id: "host".into(),
            default_harness: HarnessId::Mock,
            edge: None,
        },
    );
    sessions.set_doc_host(host.clone());
    let handle = host.open_local("chat").unwrap();
    let writer = handle.writer();
    writer
        .push_message(&entry("u1", MessageRole::User))
        .unwrap();
    writer
        .push_message(&entry("a1", MessageRole::Assistant))
        .unwrap();
    let persistence = handle.persistence.as_ref().unwrap();
    persistence.flush_sync();
    let db = rusqlite::Connection::open(dir.path().join("docs/docs.sqlite3")).unwrap();
    if fail_save {
        db.execute_batch("CREATE TRIGGER no_turn_delta BEFORE INSERT ON snapshot_deltas BEGIN SELECT RAISE(FAIL, 'disk unavailable'); END;").unwrap();
    }
    journal.note_turn_opener("chat", "u1");
    journal
        .append(
            "chat",
            &AgentEvent::Done {
                status: DoneStatus::Completed,
                result: None,
                error: None,
                session_id: None,
            },
        )
        .unwrap();
    journal.flush("chat");
    let (exported, wait_export) = std::sync::mpsc::channel();
    let (release, wait_release) = std::sync::mpsc::channel();
    persistence.after_next_export(move || {
        exported.send(()).unwrap();
        wait_release.recv_timeout(Duration::from_secs(10)).unwrap();
    });
    let inner = sessions.inner.clone();
    let slot = Arc::new(Mutex::new(Some("u1".into())));
    let settling_slot = slot.clone();
    let settling = std::thread::spawn(move || {
        writer
            .set_message_status("a1", MessageStatus::Complete)
            .unwrap();
        let mut turn = Some(OpenTurn {
            opened_by: "u1".into(),
            tail: Some("a1".into()),
            continued: false,
        });
        assert_eq!(
            settle(
                &inner,
                "chat",
                &writer,
                &mut turn,
                &settling_slot,
                TurnOutcome::Completed
            ),
            Some("a1".into())
        );
    });
    wait_export.recv_timeout(Duration::from_secs(10)).unwrap();

    // This is exactly what a fresh process would have before the gated save:
    // a durable Done, a streaming snapshot, and evidence to trigger recovery.
    let crashed_journal = RunJournal::open(dir.path().join("journal")).unwrap();
    assert!(matches!(
        crashed_journal.last_event("chat").unwrap(),
        Some((_, AgentEvent::Done { .. }))
    ));
    assert_eq!(crashed_journal.stale_sessions().unwrap(), vec!["chat"]);
    let before = loaded(&store).read_entries().unwrap();
    assert_eq!(before[1].status, Some(MessageStatus::Streaming));
    assert!(before[1].turn.is_none());
    let observing = {
        let journal = journal.clone();
        let handle = handle.clone();
        let slot = slot.clone();
        std::thread::spawn(move || {
            {
                let opener = slot.try_lock().expect("settlement save still holds the opener lock");
                assert!(opener.is_none());
                let entries = handle.doc().read_entries().unwrap();
                assert_eq!(entries[1].turn.as_ref().unwrap().opened_by, "u1");
            }
            if let Some(id) = promote {
                let mut ledger = RoutedSteerLedger {
                    opened_by: slot,
                    ..Default::default()
                };
                ledger.entries.push_back(RoutedSteer {
                    prompt: "next".into(),
                    message_id: id.into(),
                    fork_history: false,
                    after_stop: false,
                    request: None,
                    turn_gen: 1,
                });
                ledger.publish_pending_opener(&journal, "chat");
                assert_eq!(lock(&ledger.opened_by).as_deref(), Some(id));
                assert_eq!(journal.turn_opener("chat").as_deref(), Some(id));
            }
        })
    };
    // Keep persistence gated until both the read and promotion have completed.
    observing.join().unwrap();
    release.send(()).unwrap();
    settling.join().unwrap();
    assert_eq!(lock(&slot).as_deref(), promote);
    if fail_save {
        assert_eq!(journal.turn_opener("chat").as_deref(), Some("u1"));
        let failed = loaded(&store).read_entries().unwrap();
        assert_eq!(failed[1].status, Some(MessageStatus::Streaming));
        assert!(failed[1].turn.is_none());
        db.execute_batch("DROP TRIGGER no_turn_delta;").unwrap();
        persistence.flush_sync();
        // The save can retry later; keeping extra evidence is safe until
        // recovery confirms the matching durable mark.
        assert_eq!(journal.turn_opener("chat").as_deref(), Some("u1"));
    }
    let saved = loaded(&store).read_entries().unwrap();
    assert_eq!(saved[1].status, Some(MessageStatus::Complete));
    assert_eq!(saved[1].turn.as_ref().unwrap().opened_by, "u1");
    if fail_save {
        let restarted = SessionsEngine::new(
            "host".into(),
            Arc::new(RunJournal::open(dir.path().join("journal")).unwrap()),
            Arc::new(HarnessRegistry::new()),
        );
        let reopened = DocHost::new(
            store.clone(),
            crate::doc_host::DocHostConfig {
                device_id: "host".into(),
                default_harness: HarnessId::Mock,
                edge: None,
            },
        );
        restarted.set_doc_host(reopened.clone());
        assert_eq!(restarted.recover_stale().unwrap(), 1);
        assert!(
            lock(&restarted.inner.runs).is_empty(),
            "a durable Done must not replay the prompt"
        );
        let recovered = reopened
            .open_local("chat")
            .unwrap()
            .doc()
            .read_entries()
            .unwrap();
        assert_eq!(recovered.len(), 2);
        assert_eq!(
            recovered[1].turn.as_ref().unwrap().outcome,
            TurnOutcome::Completed
        );
    }
    if !fail_save {
        assert_eq!(journal.turn_opener("chat").as_deref(), promote);
    }
    if promote.is_none() && !fail_save {
        assert!(journal.stale_sessions().unwrap().is_empty());
        // Reopening the durable document does not replay or duplicate output.
        assert_eq!(saved.len(), 2);
        assert_eq!(
            saved[1].turn.as_ref().unwrap().outcome,
            TurnOutcome::Completed
        );
    }
}

#[tokio::test]
async fn settlement_keeps_recovery_evidence_until_snapshot_is_durable() {
    gated_settlement(None, false).await;
}

#[tokio::test]
async fn settlement_does_not_clear_a_later_promotion() {
    gated_settlement(Some("u2"), false).await;
}

#[tokio::test]
async fn settlement_does_not_clear_a_later_promotion_of_the_same_user() {
    gated_settlement(Some("u1"), false).await;
}

#[tokio::test]
async fn settlement_keeps_recovery_evidence_when_snapshot_save_fails() {
    gated_settlement(None, true).await;
}

#[test]
fn settlement_cleanup_matches_the_promotion_position() {
    let dir = tempfile::tempdir().unwrap();
    let journal = RunJournal::open(dir.path()).unwrap();
    journal.note_turn_opener("chat", "u1");
    let old = journal.turn_opener_with_position("chat").unwrap();
    journal
        .append(
            "chat",
            &AgentEvent::TextDelta {
                text: "answer".into(),
            },
        )
        .unwrap();
    journal.note_turn_opener("chat", "u1");
    let current = journal.turn_opener_with_position("chat").unwrap();
    assert_ne!(old.1.after_seq, current.1.after_seq);
    journal.clear_turn_opener_if("chat", &old);
    assert_eq!(
        journal.turn_opener_with_position("chat"),
        Some(current.clone())
    );
    journal.clear_turn_opener_if("chat", &current);
    assert!(journal.turn_opener("chat").is_none());
}

async fn gated_recovery(promote: bool, fail_save: bool) {
    let dir = tempfile::tempdir().unwrap();
    let journal = Arc::new(RunJournal::open(dir.path().join("journal")).unwrap());
    let store = Arc::new(zeron_sync::DocsStore::open(dir.path().join("docs")).unwrap());
    let sessions = SessionsEngine::new(
        "host".into(), journal.clone(), Arc::new(HarnessRegistry::new()),
    );
    let host = DocHost::new(store.clone(), crate::doc_host::DocHostConfig {
        device_id: "host".into(), default_harness: HarnessId::Mock, edge: None,
    });
    sessions.set_doc_host(host.clone());
    let handle = host.open_local("chat").unwrap();
    handle.doc().push_message(&entry("u1", MessageRole::User)).unwrap();
    handle.doc().push_message(&entry("a1", MessageRole::Assistant)).unwrap();
    let persistence = handle.persistence.as_ref().unwrap();
    persistence.flush_sync();
    journal.note_turn_opener("chat", "u1");
    journal.append("chat", &AgentEvent::Done {
        status: DoneStatus::Completed, result: None, error: None, session_id: None,
    }).unwrap();
    journal.flush("chat");
    let db = rusqlite::Connection::open(dir.path().join("docs/docs.sqlite3")).unwrap();
    if fail_save {
        db.execute_batch("CREATE TRIGGER no_recovery_delta BEFORE INSERT ON snapshot_deltas BEGIN SELECT RAISE(FAIL, 'disk unavailable'); END;").unwrap();
    }
    let (exported, wait_export) = std::sync::mpsc::channel();
    let (release, wait_release) = std::sync::mpsc::channel();
    persistence.after_next_export(move || {
        exported.send(()).unwrap();
        wait_release.recv_timeout(Duration::from_secs(10)).unwrap();
    });
    let recovering = sessions.clone();
    let repair = std::thread::spawn(move || recovering.recover_stale().unwrap());
    wait_export.recv_timeout(Duration::from_secs(10)).unwrap();
    let before = loaded(&store).read_entries().unwrap();
    assert_eq!(before[1].status, Some(MessageStatus::Streaming));
    assert!(before[1].turn.is_none());
    assert_eq!(journal.turn_opener("chat").as_deref(), Some("u1"));
    assert_eq!(journal.stale_sessions().unwrap(), vec!["chat"]);
    if promote {
        journal.note_turn_opener("chat", "u2");
    }
    release.send(()).unwrap();
    assert_eq!(repair.join().unwrap(), 1);
    if fail_save {
        assert_eq!(journal.turn_opener("chat").as_deref(), Some("u1"));
        assert!(loaded(&store).read_entries().unwrap()[1].turn.is_none());
        db.execute_batch("DROP TRIGGER no_recovery_delta;").unwrap();
        // Retry the production repair with an already marked in-memory tail.
        assert_eq!(sessions.recover_stale().unwrap(), 1);
    }
    let saved = loaded(&store).read_entries().unwrap();
    assert_ne!(saved[1].status, Some(MessageStatus::Streaming));
    assert_eq!(saved[1].turn.as_ref().unwrap().outcome, TurnOutcome::Completed);
    assert_eq!(journal.turn_opener("chat").as_deref(), promote.then_some("u2"));
    assert!(lock(&sessions.inner.runs).is_empty(), "repair must not replay a durable Done");
}

#[tokio::test]
async fn recovery_keeps_opener_until_repaired_snapshot_is_durable() {
    gated_recovery(false, false).await;
}

#[tokio::test]
async fn recovery_does_not_clear_a_later_promotion() {
    gated_recovery(true, false).await;
}

#[tokio::test]
async fn recovery_keeps_opener_when_repaired_snapshot_save_fails() {
    gated_recovery(false, true).await;
}

#[tokio::test]
async fn lost_turn_repair_only_clears_the_opener_after_a_successful_save() {
    for fail_save in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let journal = Arc::new(RunJournal::open(dir.path().join("journal")).unwrap());
        let store = Arc::new(zeron_sync::DocsStore::open(dir.path().join("docs")).unwrap());
        let sessions = SessionsEngine::new(
            "host".into(), journal.clone(), Arc::new(HarnessRegistry::new()),
        );
        let host = DocHost::new(store.clone(), crate::doc_host::DocHostConfig {
            device_id: "host".into(), default_harness: HarnessId::Mock, edge: None,
        });
        sessions.set_doc_host(host.clone());
        let handle = host.open_local("chat").unwrap();
        handle.doc().push_message(&entry("u1", MessageRole::User)).unwrap();
        handle.doc().push_message(&entry("a1", MessageRole::Assistant)).unwrap();
        handle.persistence.as_ref().unwrap().flush_sync();
        journal.note_turn_opener("chat", "u1");
        let db = rusqlite::Connection::open(dir.path().join("docs/docs.sqlite3")).unwrap();
        if fail_save {
            db.execute_batch("CREATE TRIGGER no_lost_turn_delta BEFORE INSERT ON snapshot_deltas BEGIN SELECT RAISE(FAIL, 'disk unavailable'); END;").unwrap();
        }
        handle.mark_abandoned_streams("lost runtime").unwrap();
        sessions.settle_lost_turn(&handle, TurnOutcome::Interrupted).unwrap();
        assert_eq!(journal.turn_opener("chat").as_deref(), fail_save.then_some("u1"));
        let saved = loaded(&store).read_entries().unwrap();
        if fail_save {
            assert_eq!(saved[1].status, Some(MessageStatus::Streaming));
            assert!(saved[1].turn.is_none());
        } else {
            assert_eq!(saved[1].status, Some(MessageStatus::Aborted));
            assert_eq!(saved[1].turn.as_ref().unwrap().outcome, TurnOutcome::Interrupted);
        }
    }
}
