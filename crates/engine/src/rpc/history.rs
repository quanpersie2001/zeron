use serde::Deserialize;
use zeron_doc::{
    ForkKind, MessagePart, MessageRole, MessageStatus, SessionMessageEntry, SubagentStatus,
    TurnOutcome, turns,
};
use zeron_proto::{Chat, ChildKind};

use super::{EngineRpc, RpcError};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreateFromHistory {
    pub chat_id: String,
    pub source_chat_id: String,
    pub mode: Mode,
    #[serde(default)]
    pub through_entry_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn rejected_source_moves_do_not_publish_into_an_ordinary_chat() {
        let dir = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(
            dir.path(), Arc::new(crate::HarnessRegistry::new()), zeron_proto::HarnessId::Mock,
            Some(crate::doc_host::EdgeConfig::with_static_token("http://127.0.0.1:1", "test")),
        ).unwrap();
        core.doc_host.disconnect_edge();
        for movement in ["host", "cwd", "delete"] {
            let source_id = format!("source-{movement}");
            let target_id = format!("target-{movement}");
            core.workspace.create_chat(&source_id, None, Some(&core.device_id), None, Some("/tmp".into())).unwrap();
            let source = core.doc_host.open_local(&source_id).unwrap();
            source.doc().push_messages(&[SessionMessageEntry {
                id: "secret".into(), role: MessageRole::Assistant,
                parts: vec![MessagePart::Text { id: "text".into(), text: "source-only text".into() }],
                created_at: 1, device_id: core.device_id.clone(), status: Some(MessageStatus::Complete),
                continuation_of: None, duration_ms: None, turn: None, context_omitted: None,
            }]).unwrap();

            let checkout = core.workspace.checkout_lock("/tmp");
            let guard = checkout.lock().unwrap();
            let rpc = core.rpc_service();
            let params = CreateFromHistory {
                chat_id: target_id.clone(), source_chat_id: source_id.clone(),
                mode: Mode::Side, through_entry_id: None,
            };
            let creating = tokio::task::spawn_blocking(move || rpc.create_from_history(params, None));
            // The final insertion owns another Arc while waiting for our lock.
            // Transcript preparation has finished; move the source at this seam.
            tokio::time::timeout(Duration::from_secs(5), async {
                while Arc::strong_count(&checkout) < 2 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }).await.unwrap();
            let before = core.doc_host.store().pending_chat_updates(&target_id).unwrap();
            match movement {
                "host" => { core.workspace.set_chat_host(&source_id, "another-device").unwrap(); }
                "cwd" => { core.workspace.set_chat_cwd(&source_id, "/moved").unwrap(); }
                "delete" => { core.workspace.delete_chat(&source_id).unwrap(); }
                _ => unreachable!(),
            }
            drop(guard);
            assert!(creating.await.unwrap().is_err());
            assert!(core.workspace.chat(&target_id).unwrap().is_none());
            assert_eq!(core.doc_host.store().pending_chat_updates(&target_id).unwrap(), before);

            core.workspace.create_chat(&target_id, None, Some(&core.device_id), None, Some("/tmp".into())).unwrap();
            assert!(core.doc_host.open_local(&target_id).unwrap().doc().read_entries().unwrap().is_empty());
        }
        core.shutdown().await;
        drop(core);
        let reopened = crate::EngineCore::assemble(
            dir.path(), Arc::new(crate::HarnessRegistry::new()), zeron_proto::HarnessId::Mock, None,
        ).unwrap();
        for movement in ["host", "cwd", "delete"] {
            assert!(reopened.doc_host.open_local(&format!("target-{movement}")).unwrap().doc().read_entries().unwrap().is_empty());
        }
        reopened.shutdown().await;
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Side,
    Branch,
}

pub(super) struct ForkWrapper {
    pub parent_chat_id: Option<String>,
}

impl EngineRpc {
    pub(super) fn create_from_history(
        &self,
        p: CreateFromHistory,
        wrapper: Option<ForkWrapper>,
    ) -> Result<Chat, RpcError> {
        if p.chat_id.trim().is_empty() {
            return Err(RpcError::BadParams("chatId must not be empty".into()));
        }
        let creating = self.workspace.history_create_lock(&p.chat_id);
        let _creating = creating.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let failed = |e: crate::EngineError| RpcError::Failed(e.to_string());
        let conflict = || RpcError::Failed("Chat id already exists".into());
        let existing = self.workspace.chat(&p.chat_id).map_err(failed)?;
        if existing.is_none() && (self.workspace.chat_id_used(&p.chat_id)
            || self.sessions.session_status(&p.chat_id).is_some()
            || self.sessions.has_run(&p.chat_id))
        {
            return Err(conflict());
        }
        let kind = match p.mode {
            Mode::Side => ForkKind::Side,
            Mode::Branch => ForkKind::Branch,
        };
        let marker_id = format!("fork:{}", p.chat_id);
        let open_target = || -> Result<_, RpcError> {
            let target = self.doc_host.open_local(&p.chat_id).map_err(failed)?;
            let entries = target.doc().read_entries_shared().map_err(|e| RpcError::Failed(e.to_string()))?;
            if entries.is_empty() {
                return Ok((target, None));
            }
            let seam = entries.iter().rev().flat_map(|entry| entry.parts.iter().rev())
                .find(|part| matches!(part, MessagePart::Fork { .. }));
            match seam {
                Some(MessagePart::Fork { id, source_chat_id, fork_kind, through_entry_id, source_title, .. })
                    if id == &marker_id && source_chat_id == &p.source_chat_id
                        && fork_kind.unwrap_or(ForkKind::Side) == kind
                        && (kind == ForkKind::Side || through_entry_id == &p.through_entry_id) =>
                    Ok((target, Some(source_title.clone()))),
                _ => Err(conflict()),
            }
        };
        // A fork snapshot is durable before its row. Only retries need to open a
        // target before source and boundary validation.
        let persisted = self.doc_host.store().has_snapshot(&p.chat_id)
            .map_err(|e| RpcError::Failed(e.to_string()))?.then(open_target).transpose()?;
        if let Some(existing) = existing {
            if matches!(persisted, Some((_, Some(_))))
                && wrapper.as_ref().is_none_or(|wrapper| {
                    existing.parent_chat_id == Some(wrapper.parent_chat_id.clone()
                        .filter(|id| !id.trim().is_empty()).unwrap_or_else(|| p.source_chat_id.clone()))
                })
            {
                return Ok(existing);
            }
            return Err(conflict());
        }
        let (source, parent_unknown) = self.workspace.chat_and_parent_unknown(&p.source_chat_id)
            .map_err(failed)?;
        let source = source
            .ok_or_else(|| RpcError::Failed("Source chat no longer exists".into()))?;
        if kind == ForkKind::Side && parent_unknown {
            return Err(RpcError::Failed("Source chat is still syncing; wait before starting a side chat".into()));
        }
        if source.device_id != self.doc_host.device_id() {
            return Err(RpcError::Failed("Fork must be created on the source device".into()));
        }
        match p.mode {
            Mode::Side if source.child_kind == Some(ChildKind::Subagent) => {
                return Err(RpcError::Failed("A child thread has no side chats".into()));
            }
            Mode::Branch => {
                if zeron_proto::is_cloud_device(&source.device_id, "") {
                    return Err(RpcError::Failed("Branching a Cloud chat isn't supported yet".into()));
                }
                if p.through_entry_id.is_none() {
                    return Err(RpcError::BadParams("throughEntryId is required for a branch".into()));
                }
            }
            Mode::Side => {}
        }
        let parent_chat_id = match p.mode {
            Mode::Side => Some(match &wrapper {
                Some(wrapper) => wrapper.parent_chat_id.clone().filter(|id| !id.trim().is_empty())
                    .unwrap_or_else(|| source.id.clone()),
                None => source.parent_chat_id.clone().unwrap_or_else(|| source.id.clone()),
            }),
            Mode::Branch => None,
        };
        let (target, source_title, copied) = if let Some((target, Some(title))) = persisted {
            (target, title, Vec::new())
        } else {
            let source_title = source.title.clone().or_else(|| source.last_message_preview.clone())
                .unwrap_or_else(|| "New session".into());
            let source_doc = self.doc_host.open(&source.id).map_err(failed)?;
            let (running, entries) = self.sessions.with_running_turn(&source.id, |opener| {
                (opener.map(str::to_owned), source_doc.doc().read_entries_shared())
            });
            let entries = entries.map_err(|e| RpcError::Failed(e.to_string()))?;
            let turns = turns(&entries, running.as_deref());
            let boundary = match p.mode {
                Mode::Side => turns.iter().enumerate().rev().find(|(_, turn)| {
                    turn.outcome == Some(TurnOutcome::Completed)
                        && entries[turn.end].role == MessageRole::Assistant
                }),
                Mode::Branch => turns.iter().enumerate().find(|(_, turn)| turn.outcome == Some(TurnOutcome::Completed)
                    && entries[turn.end].role == MessageRole::Assistant
                    && Some(&turn.last_id) == p.through_entry_id.as_ref()),
            };
            if boundary.is_none() {
                if kind == ForkKind::Branch {
                    return Err(RpcError::Failed("Only a completed response can be branched from".into()));
                }
                if wrapper.is_some() {
                    return Err(RpcError::Failed("Wait for a completed response before starting a side chat".into()));
                }
            }
            let through_entry_id = boundary.map(|(_, turn)| turn.last_id.clone());
            let running_request = if kind == ForkKind::Side {
                running.as_deref()
                    .and_then(|id| entries.iter().find(|entry| entry.id == id))
                    .map(|entry| entry.parts.iter().filter_map(|part| match part {
                        MessagePart::Text { text, .. } => Some(text.as_str()), _ => None,
                    }).collect::<Vec<_>>().join("\n").chars().take(8_000).collect::<String>())
                    .filter(|text| !text.is_empty())
            } else { None };
            let mut copied = boundary.map(|(at, boundary)| {
                let prefix = &entries[..=boundary.end];
                let mut later_openers: std::collections::HashSet<&str> = turns[at + 1..].iter()
                    .filter_map(|turn| turn.opened_by.as_deref())
                    .chain(running.as_deref())
                    .collect();
                // A continuation can reuse an opener already in the snapshot.
                for turn in &turns[..=at] {
                    if let Some(id) = turn.opened_by.as_deref() {
                        later_openers.remove(id);
                    }
                }
                // Steers are confirmed FIFO. Following users queued behind a future
                // opener belong to that turn or a later one, even before confirmation.
                let mut queued = false;
                prefix.iter()
                    .filter(|entry| {
                        if entry.role != MessageRole::User { return true; }
                        queued |= later_openers.contains(entry.id.as_str());
                        !queued
                    })
                    .map(|entry| (**entry).clone()).collect::<Vec<_>>()
            }).unwrap_or_default();
            for entry in &mut copied {
                entry.context_omitted = None;
                for part in &mut entry.parts {
                    match part {
                        MessagePart::Input { resolved, answers, .. } => {
                            if !*resolved { *answers = Some(Vec::new()); }
                            *resolved = true;
                        }
                        MessagePart::Tool { subagent_status, .. }
                            if *subagent_status == Some(SubagentStatus::Running) => {
                            *subagent_status = Some(SubagentStatus::Failed);
                        }
                        _ => {}
                    }
                }
            }
            copied.push(SessionMessageEntry {
                id: marker_id.clone(),
                role: MessageRole::System,
                parts: vec![MessagePart::Fork {
                    id: marker_id.clone(),
                    source_chat_id: source.id.clone(),
                    source_title: source_title.clone(),
                    fork_kind: Some(kind),
                    through_entry_id,
                    running_request,
                }],
                created_at: chrono::Utc::now().timestamp_millis(),
                device_id: self.doc_host.device_id().to_owned(),
                status: Some(MessageStatus::Complete),
                continuation_of: None,
                duration_ms: None,
                turn: None,
                context_omitted: None,
            });
            let (target, cached_title) = open_target()?;
            if cached_title.is_some() { copied.clear(); }
            (target, cached_title.unwrap_or(source_title), copied)
        };
        let created_at = chrono::DateTime::from_timestamp_millis(chrono::Utc::now().timestamp_millis()).unwrap();
        let mut chat = Chat {
            id: p.chat_id,
            device_id: source.device_id,
            space_id: source.space_id,
            cwd: source.cwd,
            branch: source.branch,
            checkout_id: source.checkout_id,
            source_context: source.source_context,
            config: source.config,
            created_at,
            parent_chat_id,
            child_kind: if kind == ForkKind::Side { Some(ChildKind::Side) } else { None },
            title: if kind == ForkKind::Branch { Some(source_title) } else { None },
            room_gen: Some(2),
            archived: false,
            last_message_at: None,
            last_message_preview: None,
            last_seen_at: None,
            harness_session_id: None,
            harness_session_cwd: None,
            harness_session_harness: None,
            sleep: None,
        };
        self.workspace.insert_history_chat(&source.id, &mut chat, || {
            if !copied.is_empty() {
                target.doc().push_messages(&copied)?;
            }
            self.doc_host.persist_fork(&target)
        }).map_err(failed)?;
        self.doc_host.activate_sync(&target);
        Ok(chat)
    }
}
