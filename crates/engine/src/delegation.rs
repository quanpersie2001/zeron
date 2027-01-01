use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use zeron_doc::{MessagePart, MessageRole, MessageStatus, SessionCommandPayload};
use zeron_proto::delegation::take_over::codes;
use zeron_proto::{
    Chat, CohortDisposition, CompletionWake, DelegatedInput, DelegatedStatus, DelegatedTask, DelegatedTaskView,
    DelegationBaseline, DelegationMode, DeliveryState, DoneStatus, HarnessId, MovedTask, Session, SessionStatus,
    TakeOverError, TakeOverMove, WaitingKind, WaitingOn, WakeItem, WakeKind, WakeNotice, delegation,
};

use crate::doc_host::DocHost;
use crate::sessions::SessionsEngine;
use crate::workspace_host::WorkspaceHost;

const RESULT_LIMIT: usize = 12_000;
const KEEP_SETTLED: chrono::Duration = chrono::Duration::days(3);
const KEEP_PER_PARENT: usize = 100;
const HOLDS_MACHINE: chrono::Duration = chrono::Duration::minutes(30);
const QUESTION_RETRY: Duration = Duration::from_millis(500);
const MAX_WAKE_TRIES: u32 = 8;
/// Finished moves kept for the record; unfinished ones are never dropped.
const KEEP_MOVES: usize = 50;

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub coalesce: Duration,
    pub question_grace: Duration,
    pub tick: Duration,
    pub reply_local: Duration,
    pub reply_remote: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            coalesce: Duration::from_millis(800),
            question_grace: Duration::from_secs(5),
            tick: Duration::from_secs(5),
            reply_local: Duration::from_secs(5),
            reply_remote: Duration::from_secs(120),
        }
    }
}

#[derive(Debug, Clone)]
pub struct NewTask {
    pub parent_chat_id: String,
    pub parent_turn_id: String,
    pub child_chat_id: String,
    pub target_device_id: String,
    pub message_id: String,
    pub harness: HarnessId,
    pub model: Option<String>,
    pub title: String,
    pub mode: DelegationMode,
    pub completion_wake: CompletionWake,
    pub baseline: DelegationBaseline,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct State {
    tasks: Vec<DelegatedTask>,
    stopped: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    moves: Vec<TakeOverMove>,
    /// A moved Child chat whose folder came from a Parent chat it no longer
    /// has, with that folder: it keeps working there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    folders: Vec<(String, String)>,
}

/// What a move changes. Which tasks move is decided under the ledger's lock.
#[derive(Debug, Clone, Default)]
pub(crate) struct MovePlan {
    pub from: String,
    pub to: String,
    pub children: Vec<String>,
    /// Messages in the old Parent chat that opened a turn which completed.
    pub completed: HashSet<String>,
    /// Messages the old Parent chat's transcript holds.
    pub present: HashSet<String>,
    /// Child chats with an open question the new Parent chat is told of now,
    /// with its request id.
    pub questions: Vec<(String, String)>,
    /// Child chats whose folder derives from the old Parent chat's, with
    /// that folder.
    pub folders: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct Delegations {
    inner: Arc<Store>,
}

struct Store {
    path: PathBuf,
    state: Mutex<State>,
    changed: tokio::sync::watch::Sender<u64>,
    timing: Mutex<Timing>,
    finalizing: Mutex<HashSet<String>>,
    waking: Mutex<HashSet<String>>,
    backoff: Mutex<HashMap<String, (u32, tokio::time::Instant)>>,
    asked: Mutex<HashMap<String, tokio::time::Instant>>,
    last_live: Mutex<HashMap<String, DateTime<Utc>>>,
    halt_after_commit: std::sync::atomic::AtomicBool,
    held_wakes: tokio::sync::watch::Sender<HashSet<String>>,
    commit_gate: (Mutex<(bool, bool)>, std::sync::Condvar),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Delegations {
    pub fn open(store_root: &Path) -> Self {
        let path = store_root.join("delegated-tasks.json");
        let mut state: State = std::fs::read(&path)
            .ok()
            .and_then(|bytes| match serde_json::from_slice(&bytes) {
                Ok(state) => Some(state),
                Err(error) => {
                    tracing::error!(%error, "delegated tasks couldn't be read; starting over");
                    None
                }
            })
            .unwrap_or_default();
        for task in &mut state.tasks {
            if task.is_open() {
                task.mode = DelegationMode::Async;
            }
        }
        Self {
            inner: Arc::new(Store {
                path,
                state: Mutex::new(state),
                changed: tokio::sync::watch::channel(0).0,
                timing: Mutex::new(Timing::default()),
                finalizing: Mutex::default(),
                waking: Mutex::default(),
                backoff: Mutex::default(),
                asked: Mutex::default(),
                last_live: Mutex::default(),
                halt_after_commit: std::sync::atomic::AtomicBool::new(false),
                held_wakes: tokio::sync::watch::channel(HashSet::new()).0,
                commit_gate: (Mutex::new((false, false)), std::sync::Condvar::new()),
            }),
        }
    }

    #[doc(hidden)]
    pub fn set_timing(&self, timing: Timing) {
        *lock(&self.inner.timing) = timing;
        self.inner.changed.send_modify(|n| *n += 1);
    }

    fn timing(&self) -> Timing {
        *lock(&self.inner.timing)
    }

    fn update<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        let out = {
            let mut state = lock(&self.inner.state);
            let out = change(&mut state);
            prune(&mut state);
            let written = serde_json::to_vec(&*state)
                .map_err(std::io::Error::other)
                .and_then(|bytes| {
                    let tmp = self.inner.path.with_extension("json.tmp");
                    std::fs::write(&tmp, bytes)?;
                    std::fs::rename(&tmp, &self.inner.path)
                });
            if let Err(error) = written {
                tracing::error!(%error, "delegated tasks weren't saved");
            }
            out
        };
        self.inner.changed.send_modify(|n| *n += 1);
        out
    }

    fn update_task<T>(&self, task_id: &str, change: impl FnOnce(&mut DelegatedTask) -> T) -> Option<T> {
        self.update(|state| {
            let task = state.tasks.iter_mut().find(|t| t.task_id == task_id)?;
            task.updated_at = Utc::now();
            Some(change(task))
        })
    }

    pub fn register(&self, new: NewTask) -> Result<DelegatedTask, String> {
        self.update(|state| {
            let turn = (new.parent_chat_id.clone(), new.parent_turn_id.clone());
            if state.stopped.contains(&turn) {
                return Err("This turn was stopped: it starts no more work".to_owned());
            }
            if let Some(moved) = state.moves.iter().rev().find(|m| m.children.contains(&new.child_chat_id))
                && moved.to != new.parent_chat_id
            {
                return Err(format!(
                    "That Child chat now belongs to the chat {}, which receives its results: send it work from there",
                    moved.to
                ));
            }
            let now = Utc::now();
            for old in state.tasks.iter_mut().filter(|t| {
                t.parent_chat_id == new.parent_chat_id
                    && t.child_chat_id == new.child_chat_id
                    && t.holds_parent()
                    // A result that came with a take-over is still owed.
                    && !(t.turn_chat_id.is_some() && t.status.is_settled())
            }) {
                old.delivery_state = DeliveryState::Disposed;
                old.updated_at = now;
                if !old.status.is_settled() {
                    old.status = DelegatedStatus::Cancelled;
                    old.settled_at = Some(now);
                }
            }
            let task = DelegatedTask {
                task_id: uuid::Uuid::new_v4().to_string(),
                parent_chat_id: new.parent_chat_id,
                parent_turn_id: new.parent_turn_id,
                child_chat_id: new.child_chat_id,
                target_device_id: new.target_device_id,
                message_id: new.message_id,
                harness: new.harness,
                model: new.model,
                title: new.title,
                mode: new.mode,
                status: DelegatedStatus::Queued,
                completion_wake: new.completion_wake,
                delivery_state: DeliveryState::Pending,
                delivery_message_id: None,
                baseline: new.baseline,
                saw_active: false,
                created_at: now,
                updated_at: now,
                settled_at: None,
                result: None,
                input: None,
                turn_chat_id: None,
                may_have_seen: false,
            };
            state.tasks.push(task.clone());
            Ok(task)
        })
    }

    pub fn of_parent(&self, parent: &str) -> Vec<DelegatedTask> {
        lock(&self.inner.state)
            .tasks
            .iter()
            .filter(|t| t.parent_chat_id == parent)
            .cloned()
            .collect()
    }

    pub fn views(&self, parent: &str, sessions: &[Session]) -> Vec<DelegatedTaskView> {
        let now = Utc::now();
        let stopped = lock(&self.inner.state).stopped.clone();
        self.of_parent(parent)
            .into_iter()
            .map(|task| DelegatedTaskView {
                cohort: if stopped.iter().any(|(chat, turn)| (chat.as_str(), turn.as_str()) == task.cohort()) {
                    CohortDisposition::Stopped
                } else {
                    CohortDisposition::Open
                },
                unreachable: task.is_open()
                    && task.status != DelegatedStatus::Queued
                    && row_of(sessions, &task)
                        .is_none_or(|row| zeron_proto::view::session_stale(row, now)),
                task,
            })
            .collect()
    }

    /// Changes a task only while it is still `parent`'s, under one lock.
    fn update_owned<T>(&self, parent: &str, task_id: &str, change: impl FnOnce(&mut DelegatedTask) -> T) -> Option<T> {
        self.update(|state| {
            let task = state.tasks.iter_mut().find(|t| t.task_id == task_id && t.parent_chat_id == parent)?;
            task.updated_at = Utc::now();
            Some(change(task))
        })
    }

    pub fn cancel(&self, parent: &str, task_id: &str) -> Option<DelegatedTask> {
        self.update_owned(parent, task_id, |task| {
            let before = task.clone();
            if !task.status.is_settled() {
                task.status = DelegatedStatus::Cancelled;
                task.settled_at = Some(Utc::now());
            }
            task.delivery_state = DeliveryState::Acknowledged;
            before
        })
    }

    pub fn discard(&self, parent: &str, task_id: &str) -> bool {
        self.update(|state| {
            let before = state.tasks.len();
            state.tasks.retain(|t| t.task_id != task_id || t.parent_chat_id != parent);
            state.tasks.len() != before
        })
    }

    pub fn make_async(&self, parent: &str, task_id: &str) -> bool {
        self.update_owned(parent, task_id, |task| task.mode = DelegationMode::Async)
            .is_some()
    }

    pub fn acknowledge(&self, parent: &str, task_id: &str, status: Option<DelegatedStatus>) -> bool {
        self.update_owned(parent, task_id, |task| {
            if !task.status.is_settled() {
                task.status = status.filter(|s| s.is_settled()).unwrap_or(DelegatedStatus::Completed);
                task.settled_at = Some(Utc::now());
            }
            if task.delivery_state == DeliveryState::Pending {
                task.delivery_state = DeliveryState::Acknowledged;
            }
        })
        .is_some()
    }

    pub fn stop_parent(&self, parent: &str, current_turn: Option<&str>) -> Vec<DelegatedTask> {
        let held = current_turn.is_some()
            || lock(&self.inner.state)
                .tasks
                .iter()
                .any(|t| t.parent_chat_id == parent && t.holds_parent());
        if !held {
            return Vec::new();
        }
        self.update(|state| {
            let now = Utc::now();
            let mut turns: HashSet<(String, String)> =
                current_turn.map(|turn| (parent.to_owned(), turn.to_owned())).into_iter().collect();
            let mut open = Vec::new();
            for task in state
                .tasks
                .iter_mut()
                .filter(|t| t.parent_chat_id == parent && t.holds_parent())
            {
                let (chat, turn) = task.cohort();
                turns.insert((chat.to_owned(), turn.to_owned()));
                if task.is_open() {
                    open.push(task.clone());
                    task.status = DelegatedStatus::Cancelled;
                    task.settled_at = Some(now);
                }
                task.delivery_state = DeliveryState::Disposed;
                task.updated_at = now;
            }
            for key in turns {
                if !state.stopped.contains(&key) {
                    state.stopped.push(key);
                }
            }
            open
        })
    }

    pub fn waiting_on(&self, parent: &str) -> Option<Vec<WaitingOn>> {
        let state = lock(&self.inner.state);
        let mut held = state
            .tasks
            .iter()
            .filter(|t| t.parent_chat_id == parent && t.holds_parent())
            .peekable();
        held.peek()?;
        Some(
            held.filter(|t| t.is_open())
                .map(|t| WaitingOn {
                    id: t.task_id.clone(),
                    kind: WaitingKind::SubagentChat,
                    label: t.title.clone(),
                    child_chat_id: Some(t.child_chat_id.clone()),
                    device_id: Some(t.target_device_id.clone()),
                    harness: Some(t.harness),
                    started_at: Some(t.created_at),
                })
                .collect(),
        )
    }

    fn parents(&self) -> HashSet<String> {
        lock(&self.inner.state)
            .tasks
            .iter()
            .filter(|t| t.holds_parent())
            .map(|t| t.parent_chat_id.clone())
            .collect()
    }

    fn held(&self) -> Vec<DelegatedTask> {
        lock(&self.inner.state)
            .tasks
            .iter()
            .filter(|t| t.holds_parent())
            .cloned()
            .collect()
    }

    pub fn parents_expecting(&self, now: DateTime<Utc>) -> usize {
        let last_live = lock(&self.inner.last_live);
        lock(&self.inner.state)
            .tasks
            .iter()
            .filter(|t| {
                let fresh_at = last_live
                    .get(&t.task_id)
                    .copied()
                    .map_or(t.updated_at, |seen| t.updated_at.max(seen));
                t.holds_parent() && now - fresh_at < HOLDS_MACHINE
            })
            .map(|t| t.parent_chat_id.as_str())
            .collect::<HashSet<_>>()
            .len()
    }

    /// Moves the chosen Child chats: every task of theirs that is still the
    /// old Parent chat's changes Parent chat, and the record of it is saved,
    /// or nothing changes at all.
    pub(crate) fn commit_move(&self, plan: MovePlan) -> Result<TakeOverMove, TakeOverError> {
        let record = {
            let mut state = lock(&self.inner.state);
            let mut next = state.clone();
            let now = Utc::now();
            let id = uuid::Uuid::new_v4().to_string();
            // The tool that moved them told the new Parent chat these questions.
            let told = format!("takeover-{id}");
            let mut tasks = Vec::new();
            for task in next
                .tasks
                .iter_mut()
                .filter(|t| t.parent_chat_id == plan.from && plan.children.contains(&t.child_chat_id))
            {
                task.turn_chat_id.get_or_insert_with(|| plan.from.clone());
                task.parent_chat_id = plan.to.clone();
                task.updated_at = now;
                match (task.delivery_state, task.delivery_message_id.clone()) {
                    (DeliveryState::Delivered, _) => {
                        // Still on its way to the old Parent chat, which may
                        // be reading it right now.
                        task.delivery_state = DeliveryState::Pending;
                        task.delivery_message_id = None;
                        task.may_have_seen = true;
                    }
                    (DeliveryState::Acknowledged, Some(message)) if task.status.is_settled() => {
                        if !plan.completed.contains(&message) {
                            task.delivery_state = DeliveryState::Pending;
                            task.may_have_seen = plan.present.contains(&message);
                        }
                        // Consumed there: a later move can't see that chat's
                        // transcript, so no message id is left to check.
                        task.delivery_message_id = None;
                    }
                    _ => {}
                }
                let question = plan.questions.iter().find(|(child, _)| *child == task.child_chat_id);
                if task.is_open()
                    && let Some((_, request_id)) = question
                {
                    task.input = Some(DelegatedInput { request_id: request_id.clone(), message_id: Some(told.clone()) });
                } else if let Some(input) = task.input.as_mut() {
                    input.message_id = None;
                }
                tasks.push(MovedTask {
                    task_id: task.task_id.clone(),
                    child_chat_id: task.child_chat_id.clone(),
                    may_have_seen: task.may_have_seen && task.delivery_state == DeliveryState::Pending,
                });
            }
            for (child, folder) in &plan.folders {
                if !next.folders.iter().any(|(c, _)| c == child) {
                    next.folders.push((child.clone(), folder.clone()));
                }
            }
            let record = TakeOverMove {
                id,
                from: plan.from.clone(),
                to: plan.to.clone(),
                children: plan.children.clone(),
                tasks,
                at: now,
                rows_done: false,
            };
            next.moves.push(record.clone());
            prune(&mut next);
            save_checked(&self.inner.path, &next).map_err(|error| {
                tracing::error!(%error, "a move of Child chats wasn't saved, so nothing moved");
                TakeOverError::new(
                    codes::STORAGE_FAILURE,
                    format!("Zeron couldn't save the move, so nothing moved: {error}. Try again."),
                )
            })?;
            *state = next;
            record
        };
        {
            let mut asked = lock(&self.inner.asked);
            for task in &record.tasks {
                asked.remove(&task.task_id);
            }
        }
        self.inner.changed.send_modify(|n| *n += 1);
        Ok(record)
    }

    /// A wake found or missing after a restart, for the task as it was read:
    /// a task that moved or was sent again since is left alone.
    fn settle_redelivery(&self, read: &DelegatedTask, there: bool) {
        self.update(|state| {
            let Some(task) = state.tasks.iter_mut().find(|t| {
                t.task_id == read.task_id
                    && t.parent_chat_id == read.parent_chat_id
                    && t.delivery_state == DeliveryState::Delivered
                    && t.delivery_message_id == read.delivery_message_id
            }) else {
                return;
            };
            task.updated_at = Utc::now();
            task.delivery_state = if there { DeliveryState::Acknowledged } else { DeliveryState::Pending };
        });
    }

    /// Whether every task of a wake is still `parent`'s and still its.
    fn still_this_wake(&self, parent: &str, kind: WakeKind, message_id: &str, tasks: &[DelegatedTask]) -> bool {
        let state = lock(&self.inner.state);
        tasks.iter().all(|picked| {
            state.tasks.iter().any(|t| {
                t.task_id == picked.task_id
                    && t.parent_chat_id == parent
                    && match kind {
                        WakeKind::Results => t.delivery_message_id.as_deref() == Some(message_id),
                        WakeKind::Question => {
                            t.input.as_ref().and_then(|i| i.message_id.as_deref()) == Some(message_id)
                        }
                    }
            })
        })
    }

    /// Puts what a withdrawn wake still stood for back to be sent again.
    fn withdraw_wake(&self, parent: &str, message_id: &str, tasks: &[DelegatedTask]) {
        self.update(|state| {
            for task in state
                .tasks
                .iter_mut()
                .filter(|t| t.parent_chat_id == parent && tasks.iter().any(|p| p.task_id == t.task_id))
            {
                if task.delivery_message_id.as_deref() == Some(message_id) {
                    task.delivery_state = DeliveryState::Pending;
                    task.delivery_message_id = None;
                }
                if let Some(input) = task.input.as_mut()
                    && input.message_id.as_deref() == Some(message_id)
                {
                    input.message_id = None;
                }
            }
        });
    }

    /// Holds take-overs just before they commit, to make two of them overlap.
    #[doc(hidden)]
    pub fn hold_commits(&self, hold: bool) {
        *lock(&self.inner.commit_gate.0) = (hold, false);
        self.inner.commit_gate.1.notify_all();
    }

    /// Whether a take-over is waiting at the hold.
    #[doc(hidden)]
    pub fn commit_held(&self) -> bool {
        lock(&self.inner.commit_gate.0).1
    }

    pub(crate) fn wait_commit_gate(&self) {
        let (gate, moved) = &self.inner.commit_gate;
        let mut state = lock(gate);
        while state.0 {
            state.1 = true;
            state = moved.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Stops a move after its record is saved, as a crash there would.
    #[doc(hidden)]
    pub fn halt_after_commit(&self, halt: bool) {
        self.inner.halt_after_commit.store(halt, std::sync::atomic::Ordering::Release);
    }

    pub(crate) fn halts_after_commit(&self) -> bool {
        self.inner.halt_after_commit.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Holds a chat's wakes after they're marked and before they're sent.
    #[doc(hidden)]
    pub fn hold_wakes(&self, chat: &str, hold: bool) {
        self.inner.held_wakes.send_modify(|held| {
            if hold {
                held.insert(chat.to_owned());
            } else {
                held.remove(chat);
            }
        });
    }

    pub fn moves(&self) -> Vec<TakeOverMove> {
        lock(&self.inner.state).moves.clone()
    }

    pub(crate) fn update_move(&self, id: &str, change: impl FnOnce(&mut TakeOverMove)) {
        self.update(|state| {
            if let Some(record) = state.moves.iter_mut().find(|m| m.id == id) {
                change(record);
            }
        });
    }

    /// The folder a moved Child chat keeps working in, from its old Parent chat.
    pub(crate) fn kept_folder(&self, child: &str) -> Option<String> {
        lock(&self.inner.state)
            .folders
            .iter()
            .find(|(c, _)| c == child)
            .map(|(_, folder)| folder.clone())
    }

    /// A Child chat's Parent chat by its latest move, which wins over a row
    /// that hasn't caught up yet.
    pub fn parent_by_move(&self, child: &str) -> Option<String> {
        lock(&self.inner.state)
            .moves
            .iter()
            .rev()
            .find(|m| m.children.iter().any(|c| c == child))
            .map(|m| m.to.clone())
    }
}

/// A write that reaches the disk before it counts, for a change that mustn't
/// be lost or half made.
fn save_checked(path: &Path, state: &State) -> std::io::Result<()> {
    use std::io::Write;
    let bytes = serde_json::to_vec(state).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent()
        && let Ok(dir) = std::fs::File::open(dir)
    {
        let _ = dir.sync_all();
    }
    Ok(())
}

fn prune(state: &mut State) {
    let cutoff = Utc::now() - KEEP_SETTLED;
    state.tasks.retain(|t| t.holds_parent() || t.updated_at > cutoff);
    let mut kept: HashMap<String, usize> = HashMap::new();
    let mut keep: Vec<bool> = state
        .tasks
        .iter()
        .rev()
        .map(|t| {
            let n = kept.entry(t.parent_chat_id.clone()).or_default();
            *n += 1;
            t.holds_parent() || *n <= KEEP_PER_PARENT
        })
        .collect();
    keep.reverse();
    let mut keep = keep.into_iter();
    state.tasks.retain(|_| keep.next().unwrap_or(true));
    let len = state.stopped.len();
    if len > 500 {
        state.stopped.drain(..len - 500);
    }
    let mut extra = state.moves.iter().filter(|m| m.rows_done).count().saturating_sub(KEEP_MOVES);
    state.moves.retain(|m| {
        if extra > 0 && m.rows_done {
            extra -= 1;
            return false;
        }
        true
    });
}

fn row_of<'a>(sessions: &'a [Session], task: &DelegatedTask) -> Option<&'a Session> {
    sessions
        .iter()
        .find(|s| s.chat_id == task.child_chat_id && s.device_id == task.target_device_id)
}

pub fn baseline_of(sessions: &[Session], chat: &Chat) -> DelegationBaseline {
    sessions
        .iter()
        .find(|s| s.chat_id == chat.id && s.device_id == chat.device_id)
        .map(|s| DelegationBaseline {
            last_completed_turn: s.last_completed_turn.clone(),
            last_outcome_at: s.last_turn_outcome.map(|o| o.finished_at),
        })
        .unwrap_or_default()
}

fn evidence(task: &DelegatedTask, row: Option<&Session>, now: DateTime<Utc>) -> Option<DelegatedStatus> {
    let row = row?;
    if zeron_proto::view::session_stale(row, now) {
        return None;
    }
    let outcome = row
        .last_turn_outcome
        .filter(|o| task.baseline.last_outcome_at != Some(o.finished_at));
    match row.status {
        SessionStatus::Working => Some(DelegatedStatus::Running),
        SessionStatus::AwaitingInput => Some(DelegatedStatus::AwaitingInput),
        SessionStatus::Errored => (outcome.is_some() || task.saw_active).then_some(DelegatedStatus::Failed),
        SessionStatus::Idle if row.waiting.is_some() => zeron_proto::view::waiting(Some(row), now)
            .is_some()
            .then_some(DelegatedStatus::Running),
        SessionStatus::Idle => {
            if row.last_completed_turn.is_some() && row.last_completed_turn != task.baseline.last_completed_turn {
                return Some(DelegatedStatus::Completed);
            }
            let outcome = outcome?;
            match outcome.status {
                DoneStatus::Interrupted if outcome.resumes => None,
                DoneStatus::Interrupted => Some(DelegatedStatus::Cancelled),
                DoneStatus::Errored => Some(DelegatedStatus::Failed),
                DoneStatus::Completed => None,
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct Supervisor {
    pub(crate) tasks: Delegations,
    pub(crate) sessions: SessionsEngine,
    pub(crate) doc_host: DocHost,
    pub(crate) workspace: WorkspaceHost,
}

impl Supervisor {
    pub(crate) fn spawn(self) {
        let host = self.doc_host.clone();
        host.spawn_worker(self.run());
    }

    async fn run(self) {
        let mut rows = self.workspace.merged_sessions_watch(self.sessions.watch_sessions());
        let mut chats = self.workspace.watch_chats();
        let mut changed = self.tasks.inner.changed.subscribe();
        let mut wake = zeron_sync::wake::subscribe();
        let mut commands = self.doc_host.watch_command_changes();
        let mut known: HashSet<String> = HashSet::new();
        // Recover command-only failures once, even when no child document was
        // opened by a session after restart. Heartbeats never reopen documents.
        let sessions = rows.borrow().clone();
        for task in self.tasks.held().into_iter().filter(DelegatedTask::is_open) {
            if evidence(&task, row_of(&sessions, &task), Utc::now()).is_none() {
                let _ = self.doc_host.open_local(&task.child_chat_id);
            }
        }
        self.redeliver().await;
        // Every move: a row marked done may not have reached the disk.
        for record in self.tasks.moves() {
            crate::takeover::finish(&self.workspace, &self.tasks, &record);
        }
        let mut send_revision = None;
        loop {
            let sessions = rows.borrow_and_update().clone();
            let chat_rows = chats.borrow_and_update().clone();
            let revision = (*changed.borrow_and_update(), *commands.borrow_and_update());
            let inspect_sends = send_revision.replace(revision) != Some(revision);
            let next = self.look(&sessions, &chat_rows, inspect_sends).await;
            let parents = self.tasks.parents();
            for parent in known.union(&parents) {
                self.sessions.refresh_delegated(parent);
            }
            known = parents;
            let beat_in = self
                .sessions
                .heartbeat_and_next_in(known.iter().map(String::as_str));
            let wake_in = match (next, beat_in) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            let tick = async {
                match wake_in {
                    None => std::future::pending().await,
                    Some(delay) => tokio::time::sleep(delay).await,
                }
            };
            tokio::select! {
                changed = commands.changed() => if changed.is_err() { return },
                changed = rows.changed() => if changed.is_err() { return },
                changed = chats.changed() => if changed.is_err() { return },
                changed = changed.changed() => if changed.is_err() { return },
                _ = wake.recv(), if !known.is_empty() => {}
                () = tick => {}
            }
        }
    }

    async fn redeliver(&self) {
        for task in self.tasks.held() {
            let Some(message) = task
                .delivery_message_id
                .clone()
                .filter(|_| task.delivery_state == DeliveryState::Delivered)
            else {
                continue;
            };
            let there = self
                .doc_host
                .open(&task.parent_chat_id)
                .ok()
                .and_then(|handle| handle.doc().read_entries_shared().ok())
                .is_some_and(|entries| entries.iter().any(|e| e.id == message));
            self.tasks.settle_redelivery(&task, there);
        }
    }

    async fn look(&self, sessions: &[Session], chats: &[Chat], inspect_sends: bool) -> Option<Duration> {
        let now = Utc::now();
        let mut next: Option<Duration> = None;
        if !self.tasks.halts_after_commit() {
            for record in self.tasks.moves().into_iter().filter(|m| !m.rows_done) {
                crate::takeover::finish(&self.workspace, &self.tasks, &record);
            }
        }
        for parent in self.tasks.parents() {
            let archived = chats.iter().find(|c| c.id == parent).is_some_and(|c| c.archived);
            if archived || self.workspace.chat_deleted(&parent) {
                self.stop(&parent, None);
            }
        }
        for task in self.tasks.held().into_iter().filter(DelegatedTask::is_open) {
            let child = chats.iter().find(|c| c.id == task.child_chat_id);
            let gone = match child {
                Some(child) if child.archived => Some("The person archived this chat."),
                None if self.workspace.chat_deleted(&task.child_chat_id) => Some("This chat was deleted."),
                _ => None,
            };
            if let Some(why) = gone {
                self.settle(&task.task_id, DelegatedStatus::Cancelled, Some(why.to_owned()));
                continue;
            }
            let device = child
                .map(|c| c.device_id.clone())
                .filter(|device| *device != task.target_device_id);
            if let Some(device) = device {
                self.tasks.update_task(&task.task_id, |task| task.target_device_id = device);
                continue;
            }
            let Some(status) = evidence(&task, row_of(sessions, &task), now) else {
                // Heartbeats and row refreshes aren't command changes. A new
                // task or a command/execution update is what merits this read.
                if !inspect_sends { continue; }
                let row = row_of(sessions, &task);
                let resuming = row.is_some_and(|row| row.status == zeron_proto::SessionStatus::Working
                    || row.last_turn_outcome.as_ref().is_some_and(|outcome| outcome.resumes));
                if !resuming
                    && let Some(reason) = self.doc_host.delegated_send_failure(&task.child_chat_id, &task.message_id)
                {
                    self.settle(&task.task_id, DelegatedStatus::Failed, Some(reason.into()));
                }
                continue;
            };
            if status.is_settled() {
                self.finalize(task, status);
                continue;
            }
            lock(&self.tasks.inner.last_live).insert(task.task_id.clone(), now);
            if status != task.status || (!task.saw_active && status == DelegatedStatus::Running) {
                self.tasks.update_task(&task.task_id, |task| {
                    task.status = status;
                    task.saw_active = true;
                    if status != DelegatedStatus::AwaitingInput {
                        task.input = None;
                    }
                });
                if status != DelegatedStatus::AwaitingInput {
                    lock(&self.tasks.inner.asked).remove(&task.task_id);
                }
            }
            if status == DelegatedStatus::AwaitingInput && !self.note_question(&task) {
                next = Some(QUESTION_RETRY);
            }
        }
        let open_ids: HashSet<String> = self
            .tasks
            .held()
            .into_iter()
            .filter(DelegatedTask::is_open)
            .map(|t| t.task_id)
            .collect();
        lock(&self.tasks.inner.last_live).retain(|id, _| open_ids.contains(id));
        for parent in self.tasks.parents() {
            if let Some(due) = self.wake(&parent) {
                next = Some(next.map_or(due, |n| n.min(due)));
            }
        }
        next
    }

    fn stop(&self, parent: &str, current_turn: Option<&str>) {
        for task in self.tasks.stop_parent(parent, current_turn) {
            interrupt(&self.doc_host, &task.child_chat_id);
        }
    }

    fn settle(&self, task_id: &str, status: DelegatedStatus, result: Option<String>) {
        lock(&self.tasks.inner.asked).remove(task_id);
        self.tasks.update_task(task_id, |task| {
            if task.status.is_settled() {
                return;
            }
            task.status = status;
            task.settled_at = Some(Utc::now());
            task.result = result;
            task.input = None;
        });
    }

    fn finalize(&self, task: DelegatedTask, status: DelegatedStatus) {
        if !lock(&self.tasks.inner.finalizing).insert(task.task_id.clone()) {
            return;
        }
        let this = self.clone();
        self.doc_host.spawn_worker(async move {
            let local = task.target_device_id == this.doc_host.device_id();
            let timing = this.tasks.timing();
            let limit = if local { timing.reply_local } else { timing.reply_remote };
            let deadline = tokio::time::Instant::now() + limit;
            let mut pause = Duration::from_millis(50);
            let reply = loop {
                let read = read_reply(&this.doc_host, &task);
                match read {
                    Reply::Said(text) => break Some(text),
                    Reply::Nothing if status != DelegatedStatus::Completed => break None,
                    _ if tokio::time::Instant::now() + pause >= deadline => {
                        if matches!(read, Reply::NotSent) && local {
                            this.rebase(&task);
                            lock(&this.tasks.inner.finalizing).remove(&task.task_id);
                            return;
                        }
                        break None;
                    }
                    _ => {}
                }
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(Duration::from_secs(15));
            };
            this.settle(&task.task_id, status, reply);
            lock(&this.tasks.inner.finalizing).remove(&task.task_id);
        });
    }

    fn rebase(&self, task: &DelegatedTask) {
        let sessions = self.workspace.merged_sessions(&self.sessions.watch_sessions());
        let baseline = row_of(&sessions, task).map(|s| DelegationBaseline {
            last_completed_turn: s.last_completed_turn.clone(),
            last_outcome_at: s.last_turn_outcome.map(|o| o.finished_at),
        });
        if let Some(baseline) = baseline {
            self.tasks.update_task(&task.task_id, |task| {
                task.baseline = baseline;
                task.saw_active = false;
            });
        }
    }

    fn note_question(&self, task: &DelegatedTask) -> bool {
        let Some((request_id, questions)) = open_question(&self.doc_host, &task.child_chat_id) else {
            return false;
        };
        if zeron_proto::is_approval(&questions) {
            return true;
        }
        if task.input.as_ref().is_some_and(|input| input.request_id == request_id) {
            return true;
        }
        lock(&self.tasks.inner.asked).insert(task.task_id.clone(), tokio::time::Instant::now());
        self.tasks.update_task(&task.task_id, |task| {
            task.input = Some(DelegatedInput {
                request_id,
                message_id: None,
            });
        });
        true
    }

    fn wake(&self, parent: &str) -> Option<Duration> {
        if self.sessions.turn_in_flight(parent) || lock(&self.tasks.inner.waking).contains(parent) {
            return None;
        }
        let now = tokio::time::Instant::now();
        if let Some((_, at)) = lock(&self.tasks.inner.backoff).get(parent)
            && *at > now
        {
            return Some(*at - now);
        }
        let timing = self.tasks.timing();
        let held: Vec<DelegatedTask> = self
            .tasks
            .held()
            .into_iter()
            .filter(|t| t.parent_chat_id == parent)
            .collect();
        let open_turns: HashSet<(&str, &str)> = held
            .iter()
            .filter(|t| t.is_open())
            .map(DelegatedTask::cohort)
            .collect();
        let results: Vec<DelegatedTask> = held
            .iter()
            .filter(|t| t.status.is_settled() && t.delivery_state == DeliveryState::Pending)
            .filter(|t| t.completion_wake == CompletionWake::Always || !open_turns.contains(&t.cohort()))
            .cloned()
            .collect();
        if !results.is_empty() {
            let latest = results.iter().map(|t| t.settled_at.unwrap_or(t.updated_at)).max();
            let since = latest.map_or(timing.coalesce, |at| (Utc::now() - at).to_std().unwrap_or_default());
            if since < timing.coalesce {
                return Some(timing.coalesce - since);
            }
            self.deliver(parent, WakeKind::Results, results, held);
            return None;
        }
        let mut due: Option<Duration> = None;
        let asked = lock(&self.tasks.inner.asked).clone();
        let questions: Vec<DelegatedTask> = held
            .iter()
            .filter(|t| t.is_open() && t.input.as_ref().is_some_and(|i| i.message_id.is_none()))
            .filter(|t| match asked.get(&t.task_id) {
                Some(at) if at.elapsed() < timing.question_grace => {
                    let left = timing.question_grace - at.elapsed();
                    due = Some(due.map_or(left, |d| d.min(left)));
                    false
                }
                _ => true,
            })
            .cloned()
            .collect();
        if !questions.is_empty() {
            self.deliver(parent, WakeKind::Question, questions, held);
            return None;
        }
        due
    }

    fn deliver(&self, parent: &str, kind: WakeKind, tasks: Vec<DelegatedTask>, held: Vec<DelegatedTask>) {
        lock(&self.tasks.inner.waking).insert(parent.to_owned());
        let message_id = format!("delegated-{}", uuid::Uuid::new_v4());
        let told: HashSet<&str> = tasks.iter().map(|t| t.task_id.as_str()).collect();
        let open: Vec<&DelegatedTask> = held
            .iter()
            .filter(|t| t.is_open() && (kind == WakeKind::Question || !told.contains(t.task_id.as_str())))
            .collect();
        let notice = WakeNotice {
            kind,
            tasks: tasks.iter().map(wake_item).collect(),
            open: open.len(),
        };
        let body = match kind {
            WakeKind::Results => results_body(&tasks, &open),
            WakeKind::Question => questions_body(&self.doc_host, &tasks),
        };
        let text = delegation::wake_message(&notice, &body);
        for task in &tasks {
            self.tasks.update_task(&task.task_id, |task| match kind {
                // Moved to another Parent chat since it was picked.
                _ if task.parent_chat_id != parent => {}
                WakeKind::Results => {
                    task.delivery_state = DeliveryState::Delivered;
                    task.delivery_message_id = Some(message_id.clone());
                }
                WakeKind::Question => {
                    if let Some(input) = task.input.as_mut() {
                        input.message_id = Some(message_id.clone());
                    }
                }
            });
        }
        let this = self.clone();
        let parent = parent.to_owned();
        self.doc_host.spawn_worker(async move {
            let mut held = this.tasks.inner.held_wakes.subscribe();
            let _ = held.wait_for(|held| !held.contains(&parent)).await;
            if !this.tasks.still_this_wake(&parent, kind, &message_id, &tasks) {
                // Part of it moved to another Parent chat: send none of it,
                // and let a new wake carry what is still this chat's.
                this.tasks.withdraw_wake(&parent, &message_id, &tasks);
                lock(&this.tasks.inner.waking).remove(&parent);
                this.tasks.inner.changed.send_modify(|n| *n += 1);
                return;
            }
            let sent = this.doc_host.deliver_wake(&parent, &message_id, &text).await;
            let sent = match sent {
                Ok(true) => true,
                Ok(false) => {
                    let mut backoff = lock(&this.tasks.inner.backoff);
                    let tries = backoff.get(&parent).map_or(0, |(tries, _)| *tries);
                    let next = tokio::time::Instant::now() + this.tasks.timing().tick;
                    backoff.insert(parent.clone(), (tries, next));
                    false
                }
                Err(error) => {
                    tracing::warn!(chat = %parent, %error, "delegated results weren't delivered");
                    let mut backoff = lock(&this.tasks.inner.backoff);
                    let tries = backoff.get(&parent).map_or(1, |(tries, _)| tries + 1);
                    let wait = Duration::from_secs(2u64 << tries.min(7));
                    backoff.insert(parent.clone(), (tries, tokio::time::Instant::now() + wait));
                    tries >= MAX_WAKE_TRIES
                }
            };
            if sent {
                lock(&this.tasks.inner.backoff).remove(&parent);
            }
            for task in &tasks {
                // Only what this wake still stands for: a task that moved to
                // another Parent chat, or was sent again since, isn't its.
                this.tasks.update_task(&task.task_id, |task| {
                    if task.parent_chat_id != parent {
                        return;
                    }
                    match kind {
                        WakeKind::Results
                            if task.delivery_state != DeliveryState::Delivered
                                || task.delivery_message_id.as_deref() != Some(message_id.as_str()) => {}
                        WakeKind::Results if sent => task.delivery_state = DeliveryState::Acknowledged,
                        WakeKind::Results => {
                            task.delivery_state = DeliveryState::Pending;
                            task.delivery_message_id = None;
                        }
                        WakeKind::Question => {
                            if !sent
                                && let Some(input) = task.input.as_mut()
                                && input.message_id.as_deref() == Some(message_id.as_str())
                            {
                                input.message_id = None;
                            }
                        }
                    }
                });
            }
            lock(&this.tasks.inner.waking).remove(&parent);
            this.tasks.inner.changed.send_modify(|n| *n += 1);
        });
    }
}

pub(crate) fn interrupt(doc_host: &DocHost, child: &str) {
    if let Err(error) = doc_host.queue_command(child, SessionCommandPayload::Interrupt {}) {
        tracing::warn!(chat = %child, %error, "a delegated chat couldn't be stopped");
    }
}

fn wake_item(task: &DelegatedTask) -> WakeItem {
    WakeItem {
        task_id: task.task_id.clone(),
        chat_id: task.child_chat_id.clone(),
        device_id: task.target_device_id.clone(),
        title: task.title.clone(),
        harness: task.harness,
        status: task.status,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn results_body(tasks: &[DelegatedTask], open: &[&DelegatedTask]) -> String {
    let mut body = format!(
        "{} you delegated settled. This is Zeron, not the person: nobody wrote this message. \
         Each result below is the child chat's own final reply, quoted.\n",
        plural(tasks.len(), "task", "tasks")
    );
    for task in tasks {
        let status = match task.status {
            DelegatedStatus::Failed => "failed",
            DelegatedStatus::Cancelled => "stopped before it finished",
            _ => "completed",
        };
        body.push_str(&format!(
            "\n<result task=\"{}\" chat=\"{}\" status=\"{status}\" title=\"{}\">\n",
            task.task_id,
            task.child_chat_id,
            delegation::quoted_result(&task.title).replace('"', "'"),
        ));
        match task.result.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            Some(result) => body.push_str(&delegation::quoted_result(&clip(result))),
            None => body.push_str("(No reply could be read. Use read_chat on that chat.)"),
        }
        body.push_str("\n</result>\n");
        if task.may_have_seen {
            body.push_str(
                "(The Parent chat this Child chat moved from may already have seen this result, but no turn of it finished with it.)\n",
            );
        }
    }
    if open.is_empty() {
        body.push_str("\nNothing you delegated is still running. Carry on, and finish with your reply to the person.");
    } else {
        body.push_str(&format!(
            "\nStill running: {}. Carry on with what you have, or end your turn: you're woken when they settle.",
            open.iter()
                .map(|t| format!("{} ({})", delegation::quoted_result(&t.title), t.task_id))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    body
}

fn questions_body(doc_host: &DocHost, tasks: &[DelegatedTask]) -> String {
    let mut body = "A chat you delegated to asks something before it can go on. This is Zeron, not the person. \
                    Answer with respond_to_input if you can from what you know; if only the person can, ask them \
                    in your reply and end your turn (they may answer it in that chat themselves).\n"
        .to_owned();
    for task in tasks {
        let Some((request_id, questions)) = open_question(doc_host, &task.child_chat_id) else {
            continue;
        };
        body.push_str(&format!(
            "\n<result task=\"{}\" chat=\"{}\" request=\"{request_id}\" title=\"{}\">\n",
            task.task_id,
            task.child_chat_id,
            delegation::quoted_result(&task.title).replace('"', "'"),
        ));
        for q in questions {
            body.push_str(&format!("- [{}] {}", q.id, delegation::quoted_result(&q.question)));
            if !q.options.is_empty() {
                body.push_str(&format!(
                    " (options: {})",
                    delegation::quoted_result(&q.options.join(" | "))
                ));
            }
            body.push('\n');
        }
        body.push_str("</result>\n");
    }
    body
}

fn clip(text: &str) -> String {
    if text.chars().count() <= RESULT_LIMIT {
        return text.to_owned();
    }
    let head: String = text.chars().take(RESULT_LIMIT).collect();
    format!("{head}\n… (cut short: read_chat has the rest)")
}

enum Reply {
    NotSent,
    Writing,
    Nothing,
    Said(String),
}

fn read_reply(doc_host: &DocHost, task: &DelegatedTask) -> Reply {
    let Some(entries) = doc_host
        .open(&task.child_chat_id)
        .ok()
        .and_then(|handle| handle.doc().read_entries_shared().ok())
    else {
        return Reply::NotSent;
    };
    let Some(at) = entries.iter().position(|e| e.id == task.message_id) else {
        return Reply::NotSent;
    };
    let mut said = None;
    let mut wrote = false;
    for entry in entries[at + 1..].iter().filter(|e| e.role == MessageRole::Assistant) {
        if entry.status == Some(MessageStatus::Streaming) {
            return Reply::Writing;
        }
        wrote = true;
        let mut text: Vec<&str> = Vec::new();
        for part in &entry.parts {
            match part {
                MessagePart::Text { text: t, .. } => text.push(t),
                MessagePart::Error { message, .. } => text.push(message),
                MessagePart::Tool { .. } => text.clear(),
                _ => {}
            }
        }
        let text = text.join("\n\n").trim().to_owned();
        if !text.is_empty() {
            said = Some(text);
        }
    }
    match said {
        Some(text) => Reply::Said(text),
        None if wrote => Reply::Nothing,
        None => Reply::Writing,
    }
}

pub(crate) fn open_question(doc_host: &DocHost, chat: &str) -> Option<(String, Vec<zeron_proto::UserInputQuestion>)> {
    let entries = doc_host.open(chat).ok()?.doc().read_entries_shared().ok()?;
    entries.iter().rev().flat_map(|e| e.parts.iter().rev()).find_map(|part| match part {
        MessagePart::Input {
            request_id,
            questions,
            resolved: false,
            ..
        } => Some((request_id.clone(), questions.clone())),
        _ => None,
    })
}

pub(crate) fn current_turn(doc_host: &DocHost, chat: &str) -> String {
    doc_host
        .open(chat)
        .ok()
        .and_then(|handle| handle.doc().read_entries_shared().ok())
        .and_then(|entries| {
            entries
                .iter()
                .rev()
                .find(|e| e.role == MessageRole::User)
                .map(|e| e.id.clone())
        })
        .unwrap_or_else(|| "start".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Delegations) {
        let dir = tempfile::tempdir().unwrap();
        let store = Delegations::open(dir.path());
        (dir, store)
    }

    fn new_task(child: &str, turn: &str) -> NewTask {
        NewTask {
            parent_chat_id: "parent".into(),
            parent_turn_id: turn.into(),
            child_chat_id: child.into(),
            target_device_id: "mac".into(),
            message_id: format!("m-{child}"),
            harness: HarnessId::Codex,
            model: None,
            title: child.into(),
            mode: DelegationMode::Async,
            completion_wake: CompletionWake::Always,
            baseline: DelegationBaseline::default(),
        }
    }

    fn row(status: SessionStatus) -> Session {
        Session {
            last_turn_outcome: None,
            terminal_activity: None,
            last_completed_turn: None,
            chat_id: "a".into(),
            device_id: "mac".into(),
            status,
            started_at: None,
            updated_at: Utc::now(),
            running_subagents: 0,
            background_tasks: Vec::new(),
            waiting: None,
            blocked_on_wait: false,
        }
    }

    #[test]
    fn tasks_survive_a_restart_and_a_dead_wait_is_pushed() {
        let (dir, store) = store();
        let mut new = new_task("a", "t1");
        new.mode = DelegationMode::Wait;
        let task = store.register(new).unwrap();
        let reopened = Delegations::open(dir.path());
        let kept = reopened.of_parent("parent");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].task_id, task.task_id);
        assert_eq!(kept[0].mode, DelegationMode::Async);
        assert_eq!(reopened.waiting_on("parent").unwrap()[0].child_chat_id.as_deref(), Some("a"));
        assert!(reopened.waiting_on("other").is_none());
    }

    #[test]
    fn a_follow_up_supersedes_the_childs_open_task() {
        let (_dir, store) = store();
        let first = store.register(new_task("a", "t1")).unwrap();
        let second = store.register(new_task("a", "t2")).unwrap();
        let tasks = store.of_parent("parent");
        assert_eq!(tasks[0].task_id, first.task_id);
        assert_eq!(tasks[0].delivery_state, DeliveryState::Disposed);
        assert!(tasks[1].is_open() && tasks[1].task_id == second.task_id);
        assert_eq!(store.waiting_on("parent").unwrap().len(), 1);
    }

    #[test]
    fn a_stop_disposes_what_ran_and_whatever_that_turn_starts_next() {
        let (_dir, store) = store();
        store.register(new_task("a", "t1")).unwrap();
        let done = store.register(new_task("b", "t1")).unwrap();
        store.update_task(&done.task_id, |t| t.status = DelegatedStatus::Completed);
        let stopped = store.stop_parent("parent", Some("t1"));
        assert_eq!(stopped.len(), 1, "only what still ran is stopped");
        assert_eq!(stopped[0].child_chat_id, "a");
        assert!(store.waiting_on("parent").is_none(), "the finished one's result is disposed too");
        assert!(store.register(new_task("c", "t1")).is_err());
        store.register(new_task("c", "t2")).expect("the person's next turn starts work again");
        assert_eq!(store.views("parent", &[])[0].cohort, CohortDisposition::Stopped);
        assert_eq!(store.views("parent", &[])[2].cohort, CohortDisposition::Open);
    }

    #[test]
    fn only_the_parent_acts_on_its_tasks() {
        let (_dir, store) = store();
        let task = store.register(new_task("a", "t1")).unwrap();
        assert!(store.cancel("someone", &task.task_id).is_none());
        assert!(!store.acknowledge("someone", &task.task_id, None));
        assert!(!store.make_async("someone", &task.task_id));
        assert!(!store.discard("someone", &task.task_id));
        assert!(store.waiting_on("parent").is_some());
        assert!(store.cancel("parent", &task.task_id).is_some());
        assert!(store.waiting_on("parent").is_none());
    }

    #[test]
    fn a_quiet_device_is_never_a_failure() {
        let (_dir, store) = store();
        let mut task = store.register(new_task("a", "t1")).unwrap();
        task.saw_active = true;
        let now = Utc::now();
        assert_eq!(evidence(&task, None, now), None);
        let mut quiet = row(SessionStatus::Working);
        quiet.updated_at = now - chrono::Duration::hours(5);
        assert_eq!(evidence(&task, Some(&quiet), now), None);
        quiet.updated_at = now;
        assert_eq!(evidence(&task, Some(&quiet), now), Some(DelegatedStatus::Running));
    }

    #[test]
    fn a_task_settles_on_an_end_after_it_was_sent() {
        let (_dir, store) = store();
        let mut task = store.register(new_task("a", "t1")).unwrap();
        let now = Utc::now();
        task.baseline.last_completed_turn = Some("before".into());
        let mut idle = row(SessionStatus::Idle);
        idle.last_completed_turn = Some("before".into());
        assert_eq!(evidence(&task, Some(&idle), now), None, "the turn before isn't this one");
        idle.last_completed_turn = Some("after".into());
        assert_eq!(evidence(&task, Some(&idle), now), Some(DelegatedStatus::Completed));
        idle.last_completed_turn = Some("before".into());
        idle.waiting = Some(zeron_proto::SessionWaiting { since: now, on: vec![] });
        assert_eq!(evidence(&task, Some(&idle), now), Some(DelegatedStatus::Running));
        idle.waiting = None;
        idle.last_turn_outcome = Some(zeron_proto::NativeTurnOutcome {
            status: DoneStatus::Interrupted,
            finished_at: now,
            resumes: false,
        });
        assert_eq!(evidence(&task, Some(&idle), now), Some(DelegatedStatus::Cancelled));
        idle.last_turn_outcome.as_mut().unwrap().resumes = true;
        assert_eq!(evidence(&task, Some(&idle), now), None);
        idle.last_turn_outcome.as_mut().unwrap().resumes = false;
        task.baseline.last_outcome_at = Some(now);
        assert_eq!(evidence(&task, Some(&idle), now), None);
        let mut errored = row(SessionStatus::Errored);
        errored.last_turn_outcome = Some(zeron_proto::NativeTurnOutcome {
            status: DoneStatus::Errored,
            finished_at: now + chrono::Duration::seconds(1),
            resumes: false,
        });
        assert_eq!(evidence(&task, Some(&errored), now), Some(DelegatedStatus::Failed));
    }

    #[test]
    fn what_was_told_is_forgotten_in_time_and_what_holds_never() {
        let (_dir, store) = store();
        let told = store.register(new_task("a", "t1")).unwrap();
        store.register(new_task("b", "t1")).unwrap();
        store.update(|state| {
            for task in &mut state.tasks {
                task.updated_at = Utc::now() - chrono::Duration::days(30);
            }
            let task = state.tasks.iter_mut().find(|t| t.task_id == told.task_id).unwrap();
            task.delivery_state = DeliveryState::Acknowledged;
        });
        let kept = store.of_parent("parent");
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].child_chat_id, "b");
    }

    #[test]
    fn parents_expecting_follows_live_child_evidence_past_thirty_minutes() {
        let (_dir, store) = store();
        let task = store.register(new_task("a", "t1")).unwrap();
        let now = Utc::now();
        store.update(|state| {
            state.tasks[0].updated_at = now - HOLDS_MACHINE - chrono::Duration::minutes(5);
        });
        assert_eq!(store.parents_expecting(now), 0);

        lock(&store.inner.last_live).insert(task.task_id.clone(), now - chrono::Duration::seconds(10));
        assert_eq!(store.parents_expecting(now), 1);

        lock(&store.inner.last_live).insert(
            task.task_id,
            now - HOLDS_MACHINE - chrono::Duration::seconds(1),
        );
        assert_eq!(store.parents_expecting(now), 0);
    }

    fn plan(children: &[&str]) -> MovePlan {
        MovePlan {
            from: "parent".into(),
            to: "other".into(),
            children: children.iter().map(|c| (*c).to_owned()).collect(),
            completed: HashSet::from(["wake-done".to_owned()]),
            present: HashSet::from(["wake-done".to_owned(), "wake-failed".to_owned()]),
            questions: Vec::new(),
            folders: Vec::new(),
        }
    }

    fn settle_as(store: &Delegations, id: &str, delivery: DeliveryState, message: Option<&str>) {
        store.update_task(id, |t| {
            t.status = DelegatedStatus::Completed;
            t.delivery_state = delivery;
            t.delivery_message_id = message.map(str::to_owned);
        });
    }

    #[test]
    fn a_move_takes_every_task_of_the_chosen_children_and_owes_only_what_no_turn_finished_with() {
        let (dir, store) = store();
        let running = store.register(new_task("a", "t1")).unwrap();
        let sending = store.register(new_task("b", "t1")).unwrap();
        let done = store.register(new_task("c", "t1")).unwrap();
        let failed = store.register(new_task("d", "t1")).unwrap();
        let waited = store.register(new_task("e", "t1")).unwrap();
        let stays = store.register(new_task("f", "t1")).unwrap();
        settle_as(&store, &sending.task_id, DeliveryState::Delivered, Some("wake-now"));
        settle_as(&store, &done.task_id, DeliveryState::Acknowledged, Some("wake-done"));
        settle_as(&store, &failed.task_id, DeliveryState::Acknowledged, Some("wake-failed"));
        settle_as(&store, &waited.task_id, DeliveryState::Acknowledged, None);
        let record = store.commit_move(plan(&["a", "b", "c", "d", "e"])).unwrap();
        assert_eq!(record.tasks.len(), 5);
        assert!(!record.rows_done);
        let by = |id: &str| {
            Delegations::open(dir.path()).of_parent("other").into_iter().find(|t| t.task_id == id).unwrap()
        };
        assert_eq!(by(&running.task_id).cohort(), ("parent", "t1"), "it keeps the turn it came from");
        let sent = by(&sending.task_id);
        assert_eq!((sent.delivery_state, sent.may_have_seen), (DeliveryState::Pending, true));
        assert_eq!(sent.delivery_message_id, None);
        assert_eq!(by(&done.task_id).delivery_state, DeliveryState::Acknowledged, "a finished turn had it");
        let owed = by(&failed.task_id);
        assert_eq!((owed.delivery_state, owed.may_have_seen), (DeliveryState::Pending, true));
        assert_eq!(by(&waited.task_id).delivery_state, DeliveryState::Acknowledged, "read through a wait tool");
        assert_eq!(store.of_parent("parent").len(), 1);
        assert_eq!(store.of_parent("parent")[0].task_id, stays.task_id);
        let seen: Vec<bool> = record.tasks.iter().map(|t| t.may_have_seen).collect();
        assert_eq!(seen, [false, true, false, true, false]);
    }

    #[test]
    fn a_question_the_take_over_reported_is_told_and_one_it_didnt_is_asked_again() {
        let (_dir, store) = store();
        let reported = store.register(new_task("a", "t1")).unwrap();
        let other = store.register(new_task("b", "t1")).unwrap();
        for (task, request) in [(&reported, "q-a"), (&other, "q-b")] {
            store.update_task(&task.task_id, |t| {
                t.status = DelegatedStatus::AwaitingInput;
                t.input = Some(DelegatedInput { request_id: request.into(), message_id: Some("told-parent".into()) });
            });
        }
        let record = store.commit_move(MovePlan { questions: vec![("a".into(), "q-a2".into())], ..plan(&["a", "b"]) }).unwrap();
        let moved = store.of_parent("other");
        let input = |id: &str| moved.iter().find(|t| t.task_id == id).unwrap().input.clone().unwrap();
        assert_eq!(input(&reported.task_id).request_id, "q-a2");
        assert_eq!(input(&reported.task_id).message_id, Some(format!("takeover-{}", record.id)));
        assert_eq!(input(&other.task_id).message_id, None, "the new Parent chat is asked");
    }

    #[test]
    fn what_was_disposed_or_cancelled_moves_but_never_comes_back() {
        let (_dir, store) = store();
        let old = store.register(new_task("a", "t1")).unwrap();
        store.register(new_task("a", "t2")).unwrap();
        let cancelled = store.register(new_task("b", "t1")).unwrap();
        store.cancel("parent", &cancelled.task_id).unwrap();
        store.commit_move(plan(&["a", "b"])).unwrap();
        let moved = store.of_parent("other");
        let find = |id: &str| moved.iter().find(|t| t.task_id == id).unwrap();
        assert_eq!(find(&old.task_id).delivery_state, DeliveryState::Disposed);
        assert_eq!(find(&cancelled.task_id).delivery_state, DeliveryState::Acknowledged);
        assert_eq!(find(&cancelled.task_id).status, DelegatedStatus::Cancelled);
    }

    #[test]
    fn a_move_that_isnt_saved_changes_nothing() {
        let (dir, store) = store();
        let task = store.register(new_task("a", "t1")).unwrap();
        let tmp = dir.path().join("delegated-tasks.json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        let refused = store.commit_move(plan(&["a"])).unwrap_err();
        assert_eq!(refused.code, codes::STORAGE_FAILURE);
        assert_eq!(store.of_parent("parent")[0].task_id, task.task_id);
        assert!(store.of_parent("other").is_empty() && store.moves().is_empty());
        std::fs::remove_dir(&tmp).unwrap();
        store.commit_move(plan(&["a"])).unwrap();
        assert_eq!(Delegations::open(dir.path()).of_parent("other").len(), 1);
    }

    #[test]
    fn a_moved_child_starts_no_work_for_the_parent_it_left() {
        let (_dir, store) = store();
        store.register(new_task("a", "t1")).unwrap();
        store.commit_move(plan(&["a"])).unwrap();
        let refused = store.register(new_task("a", "t2")).unwrap_err();
        assert!(refused.contains("now belongs to the chat other"), "names who has it: {refused}");
        store
            .register(NewTask { parent_chat_id: "other".into(), ..new_task("a", "t9") })
            .expect("its new Parent chat sends it work");
        let id = store.of_parent("other")[0].task_id.clone();
        assert!(store.cancel("parent", &id).is_none(), "the old Parent chat acts on it no more");
        assert!(!store.acknowledge("parent", &id, None));
    }

    #[test]
    fn an_old_ledger_loads_and_a_new_one_stays_plain_json() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("delegated-tasks.json"),
            serde_json::to_vec(&serde_json::json!({ "tasks": [{
                "taskId": "t", "parentChatId": "parent", "parentTurnId": "m", "childChatId": "a",
                "targetDeviceId": "mac", "messageId": "x", "harness": "codex", "title": "T",
                "mode": "async", "status": "running",
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
            }], "stopped": [] }))
            .unwrap(),
        )
        .unwrap();
        let store = Delegations::open(dir.path());
        assert_eq!(store.of_parent("parent")[0].cohort(), ("parent", "m"));
        store.commit_move(plan(&["a"])).unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("delegated-tasks.json")).unwrap()).unwrap();
        // What an engine without take-over reads: the same task, under its new Parent chat.
        let task: DelegatedTask = serde_json::from_value(raw["tasks"][0].clone()).unwrap();
        assert_eq!(task.parent_chat_id, "other");
        assert_eq!(raw["tasks"][0]["turnChatId"], "parent");
        assert!(raw["moves"].is_array());
    }

    #[test]
    fn finished_moves_are_bounded_and_unfinished_ones_kept() {
        let (_dir, store) = store();
        store.register(new_task("a", "t1")).unwrap();
        let unfinished = store.commit_move(plan(&["a"])).unwrap();
        for n in 0..KEEP_MOVES + 5 {
            store.update(|state| {
                state.moves.push(TakeOverMove { id: format!("m{n}"), rows_done: true, ..unfinished.clone() });
            });
        }
        let moves = store.moves();
        assert_eq!(moves.len(), KEEP_MOVES + 1);
        assert_eq!(moves[0].id, unfinished.id);
        assert_eq!(moves.last().unwrap().id, format!("m{}", KEEP_MOVES + 4));
    }

    #[test]
    fn fix04_a_result_the_old_parent_finished_with_stays_consumed_through_later_moves() {
        let (_dir, store) = store();
        let done = store.register(new_task("a", "t1")).unwrap();
        settle_as(&store, &done.task_id, DeliveryState::Acknowledged, Some("wake-done"));
        store.commit_move(plan(&["a"])).unwrap();
        // The next chat's transcript never held the old one's wake.
        store
            .commit_move(MovePlan { from: "other".into(), to: "third".into(), completed: HashSet::new(), ..plan(&["a"]) })
            .unwrap();
        assert_eq!(store.of_parent("third")[0].delivery_state, DeliveryState::Acknowledged);
    }

    #[test]
    fn fix05_a_restart_recheck_leaves_a_task_that_moved_since_it_was_read() {
        let (_dir, store) = store();
        let task = store.register(new_task("a", "t1")).unwrap();
        settle_as(&store, &task.task_id, DeliveryState::Delivered, Some("wake-old"));
        let read = store.of_parent("parent")[0].clone();
        store.commit_move(plan(&["a"])).unwrap();
        store.settle_redelivery(&read, true);
        let now = store.of_parent("other")[0].clone();
        assert_eq!(now.delivery_state, DeliveryState::Pending, "still owed to the new Parent chat");
        assert!(store.cancel("parent", &task.task_id).is_none());
        assert!(!store.discard("parent", &task.task_id) && !store.make_async("parent", &task.task_id));
        assert_eq!(store.of_parent("other").len(), 1);
    }

    #[test]
    fn fix06_a_follow_up_keeps_a_result_that_came_with_a_take_over() {
        let (_dir, store) = store();
        let task = store.register(new_task("a", "t1")).unwrap();
        settle_as(&store, &task.task_id, DeliveryState::Pending, None);
        store.commit_move(plan(&["a"])).unwrap();
        store.register(NewTask { parent_chat_id: "other".into(), ..new_task("a", "t2") }).unwrap();
        let kept = store.of_parent("other").into_iter().find(|t| t.task_id == task.task_id).unwrap();
        assert_eq!(kept.delivery_state, DeliveryState::Pending);
        // Unmoved, a follow-up still supersedes, as before.
        let own = store.register(NewTask { parent_chat_id: "other".into(), ..new_task("b", "t2") }).unwrap();
        settle_as(&store, &own.task_id, DeliveryState::Pending, None);
        store.register(NewTask { parent_chat_id: "other".into(), ..new_task("b", "t3") }).unwrap();
        let own = store.of_parent("other").into_iter().find(|t| t.task_id == own.task_id).unwrap();
        assert_eq!(own.delivery_state, DeliveryState::Disposed);
    }

    #[test]
    fn fix13_stopping_the_new_parent_closes_the_turn_a_task_came_from_not_its_own() {
        let (_dir, store) = store();
        store.register(new_task("a", "start")).unwrap();
        store.commit_move(plan(&["a"])).unwrap();
        store.stop_parent("other", None);
        store
            .register(NewTask { parent_chat_id: "other".into(), ..new_task("b", "start") })
            .expect("the new Parent chat's own start turn wasn't stopped");
        assert_eq!(store.views("other", &[]).iter().filter(|v| v.cohort == CohortDisposition::Stopped).count(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn supervisor_heartbeats_waiting_parent_even_under_constant_session_churn() {
        let dir = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(
            dir.path(),
            Arc::new(crate::HarnessRegistry::new()),
            HarnessId::Mock,
            None,
        )
        .unwrap();
        core.workspace
            .create_chat("parent", None, Some(&core.device_id), None, None)
            .unwrap();
        core.workspace
            .create_chat_with_parent("child", None, Some(&core.device_id), None, None, Some("parent".into()))
            .unwrap();
        core.workspace
            .create_chat("noisy", None, Some(&core.device_id), None, None)
            .unwrap();

        core.sessions
            .delegations()
            .register(NewTask {
                parent_chat_id: "parent".into(),
                parent_turn_id: "t1".into(),
                child_chat_id: "child".into(),
                target_device_id: core.device_id.clone(),
                message_id: "m1".into(),
                harness: HarnessId::Mock,
                model: None,
                title: "Child work".into(),
                mode: DelegationMode::Async,
                completion_wake: CompletionWake::Always,
                baseline: DelegationBaseline::default(),
            })
            .unwrap();

        tokio::time::timeout(Duration::from_secs(3), async {
            while !core
                .sessions
                .session_status("parent")
                .is_some_and(|s| s.waiting.is_some())
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("parent enters waiting");

        let old = Utc::now()
            - chrono::Duration::milliseconds(zeron_proto::view::SESSION_HEARTBEAT_MS + 5_000);
        core.sessions.set_updated_at_for_tests("parent", old);

        let churn_workspace = core.workspace.clone();
        let churn_device = core.device_id.clone();
        let churn = tokio::spawn(async move {
            for i in 0..20 {
                let mut noisy = row(if i % 2 == 0 {
                    SessionStatus::Working
                } else {
                    SessionStatus::Idle
                });
                noisy.chat_id = "noisy".into();
                noisy.device_id = churn_device.clone();
                noisy.updated_at = Utc::now();
                churn_workspace.record_session(&noisy);
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        });

        tokio::time::timeout(Duration::from_secs(2), async {
            while core
                .sessions
                .session_status("parent")
                .is_none_or(|s| s.updated_at <= old)
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("parent heartbeat must not be starved by session churn");

        let parent = core.sessions.session_status("parent").unwrap();
        assert!(parent.waiting.is_some());
        assert!(
            zeron_proto::view::waiting(Some(&parent), Utc::now()).is_some(),
            "parent waiting row remains fresh"
        );
        churn.abort();
        core.shutdown().await;
    }
}
