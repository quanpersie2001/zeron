//! A top-level chat takes over another chat's Child chats, when the person
//! asks it to (`take_over_children`).
//!
//! The ledger (`delegation::Delegations`) decides: one saved change re-points
//! every task of the chosen Child chats. Their rows follow, and rows a restart
//! cut off are done on the next start. The Child chats go on where they run.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use zeron_doc::{MessagePart, TurnOutcome};
use zeron_proto::delegation::take_over::codes;
use zeron_proto::{
    Chat, ChildKind, DeliveryState, DueResult, TakeOverAsk, TakeOverAssignment, TakeOverChat, TakeOverChild,
    TakeOverError, TakeOverMove, TakeOverQuestion, TakeOverReport, UserInputQuestion,
};

use crate::delegation::{Delegations, MovePlan};
use crate::doc_host::DocHost;
use crate::workspace_host::WorkspaceHost;

/// One take-over is weighed and made at a time, so two can't both take one
/// Child chat.
static MOVING: Mutex<()> = Mutex::new(());

/// How much of an assignment the report quotes.
const ASKED: usize = 300;

/// A Child chat's open request: its id and questions.
type Asking = Option<(String, Vec<UserInputQuestion>)>;

pub(crate) struct TakeOvers<'a> {
    pub workspace: &'a WorkspaceHost,
    pub doc_host: &'a DocHost,
    pub tasks: Delegations,
}

fn err(code: &str, message: impl Into<String>) -> TakeOverError {
    TakeOverError::new(code, message)
}

fn named(chat: &Chat) -> String {
    chat.title
        .as_deref()
        .map(zeron_proto::view::single_line)
        .filter(|t| !t.trim().is_empty())
        .map_or_else(|| chat.id.clone(), |t| format!("\"{t}\""))
}

fn is_cloud(chat: &Chat) -> bool {
    chat.device_id.starts_with(zeron_proto::CLOUD_DEVICE_PREFIX)
}

impl TakeOvers<'_> {
    fn chat(&self, id: &str) -> Result<Option<Chat>, TakeOverError> {
        if self.workspace.chat_deleted(id) {
            return Ok(None);
        }
        self.workspace
            .chat(id)
            .map_err(|e| err(codes::STORAGE_FAILURE, e.to_string()))
    }

    fn parent_chat(&self, id: &str) -> Result<Chat, TakeOverError> {
        if zeron_proto::voice::is_orchestrator_chat(id) {
            return Err(err(codes::NOT_TOP_LEVEL, "A voice chat takes over no Child chats and gives none up.").about([id.to_owned()]));
        }
        if self.workspace.chat_deleted(id) {
            return Err(err(codes::UNKNOWN_CHAT, format!("There's no chat {id}: pass its full id (list_chats shows them).")));
        }
        let (chat, unknown) = self
            .workspace
            .chat_and_parent_unknown(id)
            .map_err(|e| err(codes::STORAGE_FAILURE, e.to_string()))?;
        let chat = chat
            .ok_or_else(|| err(codes::UNKNOWN_CHAT, format!("There's no chat {id}: pass its full id (list_chats shows them).")))?;
        if unknown {
            return Err(err(
                codes::NOT_TOP_LEVEL,
                format!("{} isn't fully synced to this computer yet, so Zeron can't tell whether it is a Child chat: try again in a moment.", named(&chat)),
            )
            .about([chat.id]));
        }
        if chat.parent_chat_id.is_some() {
            return Err(err(
                codes::NOT_TOP_LEVEL,
                format!("{} is a Child chat itself: only a top-level chat is a Parent chat.", named(&chat)),
            )
            .about([chat.id]));
        }
        if is_cloud(&chat) {
            return Err(err(codes::CLOUD, format!("{} runs on Cloud, which can't take part in a take-over yet.", named(&chat)))
                .about([chat.id]));
        }
        if chat.device_id != self.doc_host.device_id() {
            return Err(err(
                codes::OTHER_ENGINE,
                format!("{} runs on another computer: only chats on one computer take over each other's Child chats.", named(&chat)),
            )
            .about([chat.id]));
        }
        Ok(chat)
    }

    /// A chat's Parent chat: its latest move's, or else its row's.
    fn parent_of(&self, chat: &Chat) -> Option<String> {
        self.tasks.parent_by_move(&chat.id).or_else(|| chat.parent_chat_id.clone())
    }

    /// `from`'s Child chats that come by default: those not archived, and
    /// archived ones with a result still due.
    fn members(&self, from: &str) -> Result<Vec<Chat>, TakeOverError> {
        let tasks = self.tasks.of_parent(from);
        let due = |child: &str| {
            tasks.iter().any(|t| t.child_chat_id == child && t.status.is_settled() && t.holds_parent())
        };
        let mut members: Vec<Chat> = self
            .workspace
            .read_chats()
            .map_err(|e| err(codes::STORAGE_FAILURE, e.to_string()))?
            .into_iter()
            .filter(|c| {
                self.parent_of(c).as_deref() == Some(from)
                    && c.child_kind == Some(ChildKind::Subagent)
                    && (!c.archived || due(&c.id))
                    && !self.workspace.chat_deleted(&c.id)
            })
            .collect();
        members.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));
        Ok(members)
    }

    /// The latest move of a Child chat, if it went from `from` to `to`.
    fn moved_before(&self, from: &str, to: &str, child: &str) -> bool {
        self.tasks
            .moves()
            .iter()
            .rev()
            .find(|m| m.children.iter().any(|c| c == child))
            .is_some_and(|m| m.from == from && m.to == to)
    }

    fn not_a_member(&self, from: &str, id: &str) -> TakeOverError {
        match self.chat(id) {
            Ok(Some(chat)) if self.parent_of(&chat).as_deref() != Some(from) => err(
                codes::NOT_A_CHILD,
                format!("{} isn't a Child chat of the chat you take over.", named(&chat)),
            ),
            Ok(Some(chat)) if chat.child_kind != Some(ChildKind::Subagent) => err(
                codes::WRONG_KIND,
                format!("{} is a side chat or a branch, not a Child chat: it stays where it is.", named(&chat)),
            ),
            Ok(Some(chat)) => err(codes::ARCHIVED, format!("{} is archived: the person can unarchive it first.", named(&chat))),
            Ok(None) => err(codes::UNKNOWN_CHAT, format!("There's no chat {id}.")),
            Err(error) => error,
        }
        .about([id.to_owned()])
    }

    /// Why a Child chat can't come to `to`, if it can't.
    fn refusal(&self, child: &Chat, to: &Chat) -> Option<TakeOverError> {
        if is_cloud(child) {
            return Some(
                err(codes::CLOUD, format!("{} runs on Cloud, which can't take part in a take-over yet.", named(child)))
                    .about([child.id.clone()]),
            );
        }
        // No config on this chat means no cap, as when it creates a chat; a
        // Child chat's unknown or unrecognised sandbox could be anything.
        let narrower = match (&child.config, &to.config) {
            (Some(child), _) if child.unrecognized_sandbox.is_some() => true,
            (Some(child), Some(to)) => zeron_proto::cap_access((child.sandbox, child.access), (to.sandbox, to.access)).2,
            (Some(_), None) => false,
            (None, _) => true,
        };
        narrower.then(|| {
            err(
                codes::NARROWER_ACCESS,
                format!(
                    "{} may do more than this chat is allowed to, so taking it over would widen this chat's reach. The person can widen this chat's access first.",
                    named(child),
                ),
            )
            .about([child.id.clone()])
        })
    }

    /// `to` takes over `from`'s Child chats: the ones named, or every one that
    /// isn't archived. All of them move, or none does. Asked again, it reports
    /// what an earlier call moved and changes nothing.
    pub fn take_over(
        &self,
        to: &str,
        from: &str,
        children: Option<&[String]>,
    ) -> Result<TakeOverReport, TakeOverError> {
        let _one = MOVING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let target = self.parent_chat(to)?;
        if target.archived {
            return Err(err(codes::ARCHIVED, "This chat is archived: the person can unarchive it first.").about([to.to_owned()]));
        }
        if from == to {
            return Err(err(codes::SAME_CHAT, "Name the other chat, the one whose Child chats this chat takes over."));
        }
        let source = self.parent_chat(from)?;
        let members = self.members(from)?;
        let (moving, already): (Vec<Chat>, Vec<String>) = match children {
            Some(ids) => {
                let unique: HashSet<&String> = ids.iter().collect();
                if ids.is_empty() || unique.len() != ids.len() {
                    return Err(err(codes::NOT_A_CHILD, "Name each Child chat once, or none to take every one."));
                }
                let mut moving = Vec::new();
                let mut already = Vec::new();
                for id in ids {
                    match members.iter().find(|c| &c.id == id) {
                        Some(chat) => moving.push(chat.clone()),
                        None if self.moved_before(from, to, id) => already.push(id.clone()),
                        None => return Err(self.not_a_member(from, id)),
                    }
                }
                (moving, already)
            }
            None => {
                let earlier = self
                    .tasks
                    .moves()
                    .into_iter()
                    .rev()
                    .find(|m| m.from == from && m.to == to)
                    .map(|m| m.children)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| self.tasks.parent_by_move(c).as_deref() == Some(to))
                    .collect();
                (members, earlier)
            }
        };
        if moving.is_empty() {
            if already.is_empty() {
                return Err(err(codes::NOTHING_TO_MOVE, format!("{} has no Child chats to take over.", named(&source))));
            }
            let asking = already.iter().map(|c| (c.clone(), self.asking(c))).collect();
            return Ok(self.report(&source, &target, &already, &asking, true));
        }
        let refused: Vec<TakeOverError> = moving.iter().filter_map(|c| self.refusal(c, &target)).collect();
        if let Some(first) = refused.first() {
            let mut error = first.clone();
            error.chat_ids = refused.iter().flat_map(|e| e.chat_ids.iter().cloned()).collect();
            if refused.len() > 1 {
                error.message = format!("{} Nothing moved: {} of the Child chats can't come here.", error.message, refused.len());
            } else {
                error.message = format!("{} Nothing moved.", error.message);
            }
            return Err(error);
        }
        let entries = self
            .doc_host
            .open(from)
            .ok()
            .and_then(|handle| handle.doc().read_entries_shared().ok())
            .unwrap_or_default();
        let mut asking: HashMap<String, Asking> = moving.iter().map(|c| (c.id.clone(), self.asking(&c.id))).collect();
        let questions = asking
            .iter()
            .filter_map(|(child, asked)| {
                let (request_id, asked) = asked.as_ref()?;
                (!zeron_proto::is_approval(asked)).then(|| (child.clone(), request_id.clone()))
            })
            .collect();
        let folders = moving
            .iter()
            .filter(|c| c.space_id.is_none() && c.device_id == source.device_id && source.cwd != target.cwd)
            .filter_map(|c| Some((c.id.clone(), source.cwd.clone()?)))
            .collect();
        self.tasks.wait_commit_gate();
        let record = self.tasks.commit_move(MovePlan {
            from: from.to_owned(),
            to: to.to_owned(),
            children: moving.iter().map(|c| c.id.clone()).collect(),
            completed: entries
                .iter()
                .filter_map(|e| e.turn.as_ref())
                .filter(|t| t.outcome == TurnOutcome::Completed)
                .map(|t| t.opened_by.clone())
                .collect(),
            present: entries.iter().map(|e| e.id.clone()).collect(),
            questions,
            folders,
        })?;
        if !self.tasks.halts_after_commit() {
            finish(self.workspace, &self.tasks, &record);
        }
        let mut reported = record.children;
        for child in already {
            asking.insert(child.clone(), self.asking(&child));
            reported.push(child);
        }
        Ok(self.report(&source, &target, &reported, &asking, false))
    }

    fn asking(&self, child: &str) -> Asking {
        crate::delegation::open_question(self.doc_host, child)
    }

    fn report(
        &self,
        from: &Chat,
        to: &Chat,
        children: &[String],
        asking: &HashMap<String, Asking>,
        already_moved: bool,
    ) -> TakeOverReport {
        let tasks = self.tasks.of_parent(&to.id);
        let mut due = Vec::new();
        let children = children
            .iter()
            .map(|id| {
                let chat = self.chat(id).ok().flatten();
                let mut own: Vec<_> = tasks.iter().filter(|t| &t.child_chat_id == id).collect();
                own.sort_by_key(|t| t.created_at);
                due.extend(
                    own.iter()
                        .filter(|t| {
                            t.status.is_settled()
                                && matches!(t.delivery_state, DeliveryState::Pending | DeliveryState::Delivered)
                        })
                        .map(|t| DueResult {
                            task_id: t.task_id.clone(),
                            child_chat_id: id.clone(),
                            may_have_seen: t.may_have_seen,
                        }),
                );
                let asking = asking.get(id).cloned().flatten();
                let approval = asking.as_ref().is_some_and(|(_, q)| zeron_proto::is_approval(q));
                TakeOverChild {
                    chat_id: id.clone(),
                    title: chat.as_ref().and_then(|c| c.title.clone()),
                    device_id: chat.as_ref().map(|c| c.device_id.clone()).unwrap_or_default(),
                    status: own.last().map(|t| t.status),
                    assignments: own
                        .iter()
                        .map(|t| TakeOverAssignment {
                            task_id: t.task_id.clone(),
                            asked: self.asked(&t.child_chat_id, &t.message_id),
                            status: t.status,
                        })
                        .collect(),
                    question: asking.filter(|_| !approval).map(|(request_id, questions)| TakeOverQuestion {
                        request_id,
                        questions: questions
                            .into_iter()
                            .map(|q| TakeOverAsk { question_id: q.id, question: q.question, options: q.options })
                            .collect(),
                    }),
                    awaits_approval: approval,
                }
            })
            .collect();
        TakeOverReport {
            from: TakeOverChat { chat_id: from.id.clone(), title: from.title.clone() },
            to: TakeOverChat { chat_id: to.id.clone(), title: to.title.clone() },
            children,
            due,
            already_moved,
        }
    }

    /// The first words of what a Child chat was sent as a task.
    fn asked(&self, child: &str, message_id: &str) -> Option<String> {
        let entries = self.doc_host.open(child).ok()?.doc().read_entries_shared().ok()?;
        let text = entries.iter().find(|e| e.id == message_id)?.parts.iter().find_map(|p| match p {
            MessagePart::Text { text, .. } => Some(text.trim().to_owned()),
            _ => None,
        })?;
        if text.is_empty() {
            return None;
        }
        let short: String = text.chars().take(ASKED).collect();
        Some(if short.len() < text.len() { format!("{short}…") } else { short })
    }
}

/// Names the new Parent chat on the moved Child chats' rows, that field only.
/// Safe to repeat; the supervisor does it again on start for a move a restart
/// cut off.
pub(crate) fn finish(workspace: &WorkspaceHost, tasks: &Delegations, record: &TakeOverMove) {
    let moves = tasks.moves();
    let mut done = true;
    for child in &record.children {
        // Moved on again since: that later move names its own Parent chat.
        let later = moves
            .iter()
            .rev()
            .find(|m| m.children.contains(child))
            .is_some_and(|m| m.id != record.id);
        let current = workspace.chat(child).ok().flatten().and_then(|c| c.parent_chat_id);
        if later || current.as_deref() == Some(record.to.as_str()) {
            continue;
        }
        if let Err(error) = workspace.set_chat_parent(child, &record.to) {
            tracing::warn!(chat = %child, %error, "a moved Child chat's row wasn't updated yet");
            done = false;
        }
    }
    if done {
        tasks.update_move(&record.id, |m| m.rows_done = true);
    }
}
