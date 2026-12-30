use serde::Deserialize;
use zeron_doc::{
    ForkKind, MessagePart, MessageRole, MessageStatus, SessionMessageEntry, SubagentStatus,
    TurnOutcome, turns,
};
use zeron_proto::{Chat, ChildKind};

use super::{EngineRpc, RpcError};

static CREATING: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CreateFromHistory {
    pub chat_id: String,
    pub source_chat_id: String,
    pub mode: Mode,
    #[serde(default)]
    pub through_entry_id: Option<String>,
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
        let _creating = CREATING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if p.chat_id.trim().is_empty() {
            return Err(RpcError::BadParams("chatId must not be empty".into()));
        }
        let failed = |e: crate::EngineError| RpcError::Failed(e.to_string());
        let kind = match p.mode {
            Mode::Side => ForkKind::Side,
            Mode::Branch => ForkKind::Branch,
        };
        let target = self.doc_host.open(&p.chat_id).map_err(failed)?;
        let existing_entries = target.doc().read_entries().map_err(|e| RpcError::Failed(e.to_string()))?;
        let marker_id = format!("fork:{}", p.chat_id);
        let matches_seam = |entries: &[SessionMessageEntry]| {
            entries.iter().rev().flat_map(|entry| entry.parts.iter().rev()).find_map(|part| {
                if let MessagePart::Fork { id, source_chat_id, fork_kind, through_entry_id, .. } = part {
                    Some(id == &marker_id && source_chat_id == &p.source_chat_id
                        && fork_kind.unwrap_or(ForkKind::Side) == kind
                        && (kind == ForkKind::Side || through_entry_id == &p.through_entry_id))
                } else { None }
            }).unwrap_or(false)
        };
        if let Some(existing) = self.workspace.chat(&p.chat_id).map_err(failed)? {
            if matches_seam(&existing_entries)
                && wrapper.as_ref().is_none_or(|wrapper| {
                    existing.parent_chat_id == Some(wrapper.parent_chat_id.clone()
                        .filter(|id| !id.trim().is_empty()).unwrap_or_else(|| p.source_chat_id.clone()))
                })
            {
                return Ok(existing);
            }
            return Err(RpcError::Failed("Chat id already exists".into()));
        }
        if !existing_entries.is_empty() && !matches_seam(&existing_entries) {
            return Err(RpcError::Failed("Chat id already exists".into()));
        }
        let source = self.workspace.chat(&p.source_chat_id).map_err(failed)?
            .ok_or_else(|| RpcError::Failed("Source chat no longer exists".into()))?;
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
        let mut source_title = source.title.clone().or_else(|| source.last_message_preview.clone())
            .unwrap_or_else(|| "New session".into());
        if !existing_entries.is_empty() {
            // A persisted seam is the snapshot's title, even if its source was renamed meanwhile.
            if let Some(title) = existing_entries.iter().rev().flat_map(|entry| entry.parts.iter().rev())
                .find_map(|part| match part { MessagePart::Fork { source_title, .. } => Some(source_title), _ => None })
            {
                source_title = title.clone();
            }
        } else {
            let source_doc = self.doc_host.open(&source.id).map_err(failed)?;
            let running = self.sessions.running_turn(&source.id);
            let entries = source_doc.doc().read_entries().map_err(|e| RpcError::Failed(e.to_string()))?;
            let turns = turns(&entries, running.as_deref());
            let boundary = match p.mode {
                Mode::Side => turns.iter().rev().find(|turn| turn.outcome == Some(TurnOutcome::Completed)),
                Mode::Branch => turns.iter().find(|turn| turn.outcome == Some(TurnOutcome::Completed)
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
            let through_entry_id = boundary.map(|turn| turn.last_id.clone());
            let running_request = if kind == ForkKind::Side {
                running.as_deref().or_else(|| turns.iter().find(|turn| turn.outcome.is_none())
                    .and_then(|turn| turn.opened_by.as_deref()))
                    .and_then(|id| entries.iter().find(|entry| entry.id == id))
                    .map(|entry| entry.parts.iter().filter_map(|part| match part {
                        MessagePart::Text { text, .. } => Some(text.as_str()), _ => None,
                    }).collect::<Vec<_>>().join("\n").chars().take(8_000).collect::<String>())
                    .filter(|text| !text.is_empty())
            } else { None };
            let mut copied = boundary.map(|boundary| {
                // A queued opener can precede an earlier response, but continuations can reuse its opener.
                let later_openers: std::collections::HashSet<&str> = turns.iter()
                    .filter(|turn| turn.end > boundary.end)
                    .filter_map(|turn| turn.opened_by.as_deref())
                    .chain(running.as_deref())
                    .filter(|id| !turns.iter().any(|turn| turn.end <= boundary.end
                        && turn.opened_by.as_deref() == Some(*id)))
                    .collect();
                entries[..=boundary.end].iter()
                    .filter(|entry| entry.role != MessageRole::User || !later_openers.contains(entry.id.as_str()))
                    .cloned().collect::<Vec<_>>()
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
                    id: marker_id,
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
            target.doc().push_messages(&copied).map_err(|e| RpcError::Failed(e.to_string()))?;
        }
        self.doc_host.persist_fork(&target).map_err(failed)?;
        let created_at = chrono::DateTime::from_timestamp_millis(chrono::Utc::now().timestamp_millis()).unwrap();
        let chat = Chat {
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
        self.workspace.import_chat_row(&chat).map_err(failed)?;
        Ok(chat)
    }
}
