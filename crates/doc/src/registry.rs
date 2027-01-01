use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use zeron_proto::{Chat, ChatConfig, Device, MAX_SIDEBAR_PINS, Session, SidebarPreferences, Space};

use crate::schema::DocError;
use crate::workspace::{DeletedSpace, WorkspaceState};

pub const KIND_DEVICES: &str = "devices";
pub const KIND_SPACES: &str = "spaces";
pub const KIND_CHATS: &str = "chats";
pub const KIND_SESSIONS: &str = "sessions";
pub const KIND_PREFERENCES: &str = "preferences";

const CHAT_PARENT: &str = "parentChatId";
const CHAT_PARENT_CLAIM: &str = "parentClaim";

pub const SIDEBAR_PINS_STATE_ID: &str = "sidebarPins";
pub const KIND_SIDEBAR_PINS: &str = "sidebarPins";
pub const KIND_REPOSITORY_LOOKS: &str = "repositoryLooks";
mod cloud_agents;
pub use cloud_agents::{CloudAgentChoice, CloudAgentChoices, KIND_CLOUD_AGENTS};
mod op_budget;
mod repository_looks;
mod row_cache;
mod sidebar_pins;
mod sidebar_sections;

pub const REGISTRY_DOC_ID: &str = "registry1";

pub fn encode_hlc(ms: i64, counter: u32, device: &str) -> String {
    format!("{ms:013}-{counter:06}-{device}")
}

fn hlc_newer(a: &str, b: Option<&str>) -> bool {
    match b {
        None => true,
        Some(b) => a > b,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HlcClock {
    last_ms: i64,
    counter: u32,
}

impl HlcClock {
    fn next(&mut self, now_ms: i64, device: &str) -> String {
        if now_ms > self.last_ms {
            self.last_ms = now_ms;
            self.counter = 0;
        } else {
            self.counter += 1;
            if self.counter > 999_999 {
                self.last_ms += 1;
                self.counter = 0;
            }
        }
        encode_hlc(self.last_ms, self.counter, device)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRow {
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub del_hlc: Option<String>,
    #[serde(default)]
    pub fields: BTreeMap<String, Value>,
    #[serde(default)]
    pub clocks: BTreeMap<String, String>,
}

impl RegistryRow {
    fn tombstone(kind: &str, id: &str, hlc: String) -> Self {
        Self {
            kind: kind.to_string(),
            id: id.to_string(),
            seq: 0,
            deleted: true,
            del_hlc: Some(hlc),
            fields: BTreeMap::new(),
            clocks: BTreeMap::new(),
        }
    }

    fn max_clock(&self) -> Option<&str> {
        let mut max = self.del_hlc.as_deref();
        for clock in self.clocks.values() {
            if max.is_none_or(|m| clock.as_str() > m) {
                max = Some(clock);
            }
        }
        max
    }

    fn lacks_chat_parent_decision(&self) -> bool {
        self.kind == KIND_CHATS
            && !self.deleted
            && !self.fields.contains_key(CHAT_PARENT)
            && !self.clocks.contains_key(CHAT_PARENT)
    }

    fn has_current_parent_claim(&self) -> bool {
        // The marker describes one identity write, not subsequent creates.
        self.fields.contains_key(CHAT_PARENT_CLAIM)
            && self.clocks.get(CHAT_PARENT_CLAIM) >= self.clocks.get("id")
    }

    fn legacy_top_level_parent_clock(&self) -> Option<&str> {
        if !self.lacks_chat_parent_decision() || self.has_current_parent_claim() {
            return None;
        }
        // Field-only seeds dropped the null parent write. A complete create
        // wrote these fields with id; a partial claim and subsequent updates
        // did not. In particular, roomGen survives a later archive on normal
        // creates, and title/config can do the same on legacy imports.
        let id = self.clocks.get("id")?;
        [
            "archived",
            "roomGen",
            "title",
            "config",
            "branch",
            "checkoutId",
            "lastMessageAt",
            "harnessSessionId",
            "lastSeenAt",
        ]
        .into_iter()
        .any(|field| self.clocks.get(field) == Some(id))
        .then_some(id.as_str())
    }

    fn preserve_chat_parent(&mut self, previous: Option<&Self>) {
        if !self.lacks_chat_parent_decision()
            || self.has_current_parent_claim()
            || self.legacy_top_level_parent_clock().is_some()
        {
            return;
        }
        let Some(previous) = previous.filter(|row| {
            !row.deleted
                && row.del_hlc == self.del_hlc
                && self.clocks.get("id").is_some_and(|id| row.clocks.get("id") == Some(id))
                && !row.fields.contains_key(CHAT_PARENT)
        }) else {
            return;
        };
        let Some(clock) = previous
            .clocks
            .get(CHAT_PARENT)
            .map(String::as_str)
            .or_else(|| previous.legacy_top_level_parent_clock())
        else {
            return;
        };
        // An older room can send a replacement row after an archive erased
        // the only create witness. Keep the null for this same creation, at
        // its original clock, and never override an incoming parent decision.
        self.clocks.insert(CHAT_PARENT.into(), clock.to_owned());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpKind {
    Upsert,
    Update,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RowOp {
    pub kind: String,
    pub id: String,
    pub op: OpKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<BTreeMap<String, Value>>,
    pub hlc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clocks: Option<BTreeMap<String, String>>,
}

impl RowOp {
    fn clock_for<'a>(&'a self, field: &str) -> &'a str {
        self.clocks
            .as_ref()
            .and_then(|c| c.get(field))
            .map_or(self.hlc.as_str(), String::as_str)
    }
}

pub fn apply_op(row: Option<&RegistryRow>, op: &RowOp) -> (Option<RegistryRow>, bool) {
    if op.op == OpKind::Delete {
        return match row {
            None => (
                Some(RegistryRow::tombstone(&op.kind, &op.id, op.hlc.clone())),
                true,
            ),
            Some(row) => {
                let beats = if row.deleted {
                    hlc_newer(&op.hlc, row.del_hlc.as_deref())
                } else {
                    hlc_newer(&op.hlc, row.max_clock())
                };
                if beats {
                    let mut gone = row.clone();
                    gone.deleted = true;
                    gone.del_hlc = Some(op.hlc.clone());
                    gone.fields.clear();
                    gone.clocks.clear();
                    (Some(gone), true)
                } else {
                    (Some(row.clone()), false)
                }
            }
        };
    }

    let mut base = match row {
        None => {
            if op.op == OpKind::Update {
                return (None, false);
            }
            RegistryRow {
                kind: op.kind.clone(),
                id: op.id.clone(),
                seq: 0,
                deleted: false,
                del_hlc: None,
                fields: BTreeMap::new(),
                clocks: BTreeMap::new(),
            }
        }
        Some(row) if row.deleted => {
            if op.op == OpKind::Update || !hlc_newer(&op.hlc, row.del_hlc.as_deref()) {
                return (Some(row.clone()), false);
            }
            RegistryRow {
                kind: row.kind.clone(),
                id: row.id.clone(),
                seq: row.seq,
                deleted: false,
                del_hlc: row.del_hlc.clone(),
                fields: BTreeMap::new(),
                clocks: BTreeMap::new(),
            }
        }
        Some(row) => row.clone(),
    };

    let mut changed = row.is_none() || (row.is_some_and(|r| r.deleted) && !base.deleted);
    if let Some(set) = &op.set {
        for (key, value) in set {
            let clock = op.clock_for(key);
            if !hlc_newer(clock, base.clocks.get(key).map(String::as_str)) {
                continue;
            }
            if value.is_null() {
                base.fields.remove(key);
            } else {
                base.fields.insert(key.clone(), value.clone());
            }
            base.clocks.insert(key.clone(), clock.to_string());
            changed = true;
        }
    }
    if changed {
        base.deleted = false;
        (Some(base), true)
    } else {
        (Some(base), false)
    }
}

pub fn row_to_seed_op(row: &RegistryRow) -> RowOp {
    if row.deleted {
        return RowOp {
            kind: row.kind.clone(),
            id: row.id.clone(),
            op: OpKind::Delete,
            set: None,
            hlc: row
                .del_hlc
                .clone()
                .unwrap_or_else(|| encode_hlc(0, 0, "seed")),
            clocks: None,
        };
    }
    // Null writes live only in clocks after application. Replay them too so
    // reseeding keeps deletions and explicit top-level parent decisions.
    let mut set = row.fields.clone();
    let mut clocks = row.clocks.clone();
    if let Some(clock) = row.legacy_top_level_parent_clock() {
        clocks.insert(CHAT_PARENT.into(), clock.to_owned());
    }
    for key in clocks.keys() {
        set.entry(key.clone()).or_insert(Value::Null);
    }
    RowOp {
        kind: row.kind.clone(),
        id: row.id.clone(),
        op: OpKind::Upsert,
        set: Some(set),
        hlc: row
            .max_clock()
            .map(str::to_string)
            .unwrap_or_else(|| encode_hlc(0, 0, "seed")),
        clocks: Some(clocks),
    }
}

pub fn coalesce_ops(a: &RowOp, b: &RowOp) -> Option<RowOp> {
    if a.kind != b.kind || a.id != b.id {
        return None;
    }
    let (op, hlc) = match (a.op, b.op) {
        (OpKind::Delete, _) | (_, OpKind::Delete) => return None,
        (_, OpKind::Update) => (a.op, a.hlc.clone()),
        (OpKind::Upsert, OpKind::Upsert) if b.hlc <= a.hlc || shadows(b, a) => {
            (OpKind::Upsert, a.hlc.clone().max(b.hlc.clone()))
        }
        (OpKind::Update, OpKind::Upsert) if shadows(b, a) => (OpKind::Upsert, b.hlc.clone()),
        _ => return None,
    };
    let mut writes: BTreeMap<String, (Value, String)> = BTreeMap::new();
    for (key, value) in a.set.iter().flatten() {
        writes.insert(key.clone(), (value.clone(), a.clock_for(key).to_string()));
    }
    for (key, value) in b.set.iter().flatten() {
        let clock = b.clock_for(key);
        if writes
            .get(key)
            .is_none_or(|(_, prev)| hlc_newer(clock, Some(prev)))
        {
            writes.insert(key.clone(), (value.clone(), clock.to_string()));
        }
    }
    let mut set = BTreeMap::new();
    let mut clocks = BTreeMap::new();
    for (key, (value, clock)) in writes {
        if clock != hlc {
            clocks.insert(key.clone(), clock);
        }
        set.insert(key, value);
    }
    let merged = RowOp {
        kind: a.kind.clone(),
        id: a.id.clone(),
        op,
        set: Some(set),
        hlc,
        clocks: (!clocks.is_empty()).then_some(clocks),
    };
    fits_op_budget(&merged).then_some(merged)
}

pub const MAX_OP_BYTES: usize = 16 * 1024;

const MAX_OPS_PER_BATCH: usize = 400;

fn fits_op_budget(op: &RowOp) -> bool {
    op_budget::surely_fits(op)
}

fn session_signal(op: &RowOp) -> (Option<&Value>, Option<&Value>) {
    let field = |name: &str| op.set.as_ref().and_then(|s| s.get(name));
    (field("status"), field("lastCompletedTurn"))
}

fn chat_gates_notifications(op: &RowOp) -> bool {
    op.op != OpKind::Update
        || op.set.as_ref().is_some_and(|s| {
            ["title", "archived", "parentChatId"]
                .iter()
                .any(|k| s.contains_key(*k))
        })
}

fn shadows(b: &RowOp, a: &RowOp) -> bool {
    let b_set = b.set.as_ref();
    a.set.iter().flatten().all(|(key, _)| {
        b_set.is_some_and(|s| s.contains_key(key))
            && hlc_newer(b.clock_for(key), Some(a.clock_for(key)))
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingBatch {
    pub batch: String,
    pub ops: Vec<RowOp>,
    #[serde(default, skip_serializing)]
    pub in_flight: bool,
    /// True while the HTTPS fallback holds it ([`RegistryDoc::take_pushable_over_https`]):
    /// the socket's push stops at it instead of going on to the batches
    /// queued after it, so no later write reaches the room before it (an
    /// update overtaking the upsert that creates its row is a no-op there,
    /// and acked).
    #[serde(default, skip_serializing)]
    pub over_https: bool,
    /// The room refused it in a way a retry may yet pass (a field an older
    /// room doesn't know; [`RegistryDoc::hold_batch`]). It is still retried,
    /// but no later batch writing one of its rows is pushed, on either
    /// transport, until it is acked: an update of a row it creates would be
    /// a no-op in the room, and acked, so lost. Persisted, so a restart
    /// doesn't send them together either.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateOutcome {
    Delta,
    Replaced,
    Reseeded,
}

const CURRENT_RESYNC_EPOCH: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedState {
    v: u32,
    #[serde(default)]
    resync_epoch: u32,
    device_id: String,
    server_seq: u64,
    gc_floor: u64,
    clock: HlcClock,
    #[serde(default)]
    local_writes: bool,
    rows: Vec<RegistryRow>,
    pending: Vec<PendingBatch>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedDelta {
    v: u32,
    resync_epoch: u32,
    server_seq: u64,
    gc_floor: u64,
    clock: HlcClock,
    local_writes: bool,
    rows: Vec<RegistryRow>,
    pending: Vec<PendingBatch>,
}

pub struct RegistryDoc {
    device_id: String,
    authoritative: HashMap<String, HashMap<String, RegistryRow>>,
    server_seq: u64,
    gc_floor: u64,
    clock: HlcClock,
    pending: Vec<PendingBatch>,
    local_only: bool,
    local_writes: bool,
    // Single-consumer deletion evidence; None requests a full scan after load/reset.
    deletion_changes: Option<HashSet<String>>,
    generation: u64,
    cache: std::sync::Mutex<row_cache::RowCache>,
    unsaved: Option<HashSet<(String, String)>>,
    rows_parsed: std::sync::atomic::AtomicU64,
}

impl RegistryDoc {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            authoritative: HashMap::new(),
            server_seq: 0,
            gc_floor: 0,
            clock: HlcClock::default(),
            pending: Vec::new(),
            local_only: false,
            local_writes: false,
            deletion_changes: None,
            generation: 0,
            cache: std::sync::Mutex::new(row_cache::RowCache::default()),
            unsaved: Some(HashSet::new()),
            rows_parsed: std::sync::atomic::AtomicU64::new(0),
        }
    }

    fn cache_mut(&mut self) -> &mut row_cache::RowCache {
        self.cache.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn touch_row(&mut self, kind: &str, id: &str) {
        self.note_deletion_change(kind, id);
        self.cache_mut().touch(kind, id);
        if let Some(unsaved) = &mut self.unsaved {
            unsaved.insert((kind.to_owned(), id.to_owned()));
        }
    }

    fn touch_overlay(&mut self, kind: &str, id: &str) {
        self.note_deletion_change(kind, id);
        self.cache_mut().touch(kind, id);
    }

    fn touch_ops<'a>(&mut self, ops: impl IntoIterator<Item = &'a RowOp>) {
        let keys: Vec<(String, String)> =
            ops.into_iter().map(|op| (op.kind.clone(), op.id.clone())).collect();
        for (kind, id) in keys {
            self.touch_overlay(&kind, &id);
        }
    }

    fn note_deletion_change(&mut self, kind: &str, id: &str) {
        if kind == KIND_CHATS && let Some(changed) = &mut self.deletion_changes {
            changed.insert(id.to_owned());
        }
    }

    fn touch_everything(&mut self) {
        self.deletion_changes = None;
        self.cache_mut().touch_all();
        self.unsaved = None;
    }

    pub fn kind_version(&self, kind: &str) -> u64 {
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .version(kind)
    }

    pub fn rows_parsed(&self) -> u64 {
        self.rows_parsed.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn cursor(&self) -> u64 {
        self.server_seq
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn pending_ops_len(&self) -> usize {
        self.pending.iter().map(|b| b.ops.len()).sum()
    }

    pub fn set_local_only(&mut self, local_only: bool) {
        self.local_only = local_only;
        if local_only {
            let pending = std::mem::take(&mut self.pending);
            if pending.is_empty() {
                return;
            }
            self.touch_ops(pending.iter().flat_map(|b| &b.ops));
            let ops: usize = pending.iter().map(|b| b.ops.len()).sum();
            tracing::info!(
                batches = pending.len(),
                ops,
                "registry: folded queued writes into the local-only replica"
            );
            self.generation += 1;
            self.local_writes = true;
            for batch in pending {
                for op in &batch.ops {
                    self.fold_op(op);
                }
            }
        } else if self.local_writes {
            self.local_writes = false;
            let seed: Vec<RowOp> = self
                .authoritative
                .values()
                .flat_map(|m| m.values())
                .map(row_to_seed_op)
                .collect();
            self.enqueue_ops(seed);
        }
    }

    fn fold_op(&mut self, op: &RowOp) {
        let row = self.authoritative.get(&op.kind).and_then(|m| m.get(&op.id));
        if let (Some(next), true) = apply_op(row, op) {
            self.put_authoritative(next);
        }
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, DocError> {
        let rows = self
            .authoritative
            .values()
            .flat_map(|m| m.values().cloned())
            .collect();
        let state = PersistedState {
            v: 1,
            resync_epoch: CURRENT_RESYNC_EPOCH,
            device_id: self.device_id.clone(),
            server_seq: self.server_seq,
            gc_floor: self.gc_floor,
            clock: self.clock.clone(),
            local_writes: self.local_writes,
            rows,
            pending: self.pending.clone(),
        };
        Ok(serde_json::to_vec(&state)?)
    }

    pub fn delta_bytes(&self) -> Result<Option<Vec<u8>>, DocError> {
        let Some(unsaved) = &self.unsaved else {
            return Ok(None);
        };
        let rows = unsaved
            .iter()
            .filter_map(|(kind, id)| self.authoritative.get(kind)?.get(id).cloned())
            .collect();
        let delta = PersistedDelta {
            v: 1,
            resync_epoch: CURRENT_RESYNC_EPOCH,
            server_seq: self.server_seq,
            gc_floor: self.gc_floor,
            clock: self.clock.clone(),
            local_writes: self.local_writes,
            rows,
            pending: self.pending.clone(),
        };
        Ok(Some(serde_json::to_vec(&delta)?))
    }

    pub fn mark_saved(&mut self) {
        self.unsaved = Some(HashSet::new());
    }

    pub fn from_saved(
        base: &[u8],
        chain: &[Vec<u8>],
        tail: &[Vec<u8>],
        device_id: &str,
    ) -> Result<(Self, bool), DocError> {
        let state: PersistedState = serde_json::from_slice(base)?;
        let mut doc = Self::from_state(state, device_id)?;
        let mut after_break: Vec<&Vec<u8>> = Vec::new();
        for (i, bytes) in chain.iter().enumerate() {
            match serde_json::from_slice::<PersistedDelta>(bytes) {
                Ok(delta) if delta.v == 1 => doc.apply_delta(delta),
                _ => {
                    tracing::warn!(at = i, deltas = chain.len(), "registry delta did not decode; loading up to the one before it");
                    after_break.extend(&chain[i + 1..]);
                    after_break.push(bytes);
                    break;
                }
            }
        }
        after_break.extend(tail);
        let clean = after_break.is_empty();
        if !clean {
            let mut known: HashSet<String> = doc.pending.iter().map(|b| b.batch.clone()).collect();
            for bytes in after_break {
                if let Ok(delta) = serde_json::from_slice::<PersistedDelta>(bytes) {
                    for batch in delta.pending {
                        if known.insert(batch.batch.clone()) {
                            doc.pending.push(batch);
                        }
                    }
                }
            }
        }
        doc.coalesce_loaded();
        doc.unsaved = Some(HashSet::new());
        Ok((doc, clean))
    }

    fn apply_delta(&mut self, delta: PersistedDelta) {
        self.server_seq = if delta.resync_epoch < CURRENT_RESYNC_EPOCH {
            0
        } else {
            delta.server_seq
        };
        self.gc_floor = delta.gc_floor;
        self.clock = delta.clock;
        self.local_writes = delta.local_writes;
        self.pending = delta.pending;
        for row in delta.rows {
            self.put_authoritative(row);
        }
        self.cache_mut().touch_all();
    }

    pub fn from_bytes(bytes: &[u8], device_id: &str) -> Result<Self, DocError> {
        let state: PersistedState = serde_json::from_slice(bytes)?;
        let mut doc = Self::from_state(state, device_id)?;
        doc.coalesce_loaded();
        Ok(doc)
    }

    fn from_state(state: PersistedState, device_id: &str) -> Result<Self, DocError> {
        if state.v != 1 {
            return Err(DocError::Schema(format!(
                "unknown registry snapshot version {}",
                state.v
            )));
        }
        let mut doc = Self::new(device_id);
        if state.resync_epoch < CURRENT_RESYNC_EPOCH {
            doc.server_seq = 0;
        } else {
            doc.server_seq = state.server_seq;
        }
        doc.gc_floor = state.gc_floor;
        doc.clock = state.clock;
        doc.local_writes = state.local_writes;
        doc.pending = state.pending;
        for row in state.rows {
            doc.authoritative
                .entry(row.kind.clone())
                .or_default()
                .insert(row.id.clone(), row);
        }
        Ok(doc)
    }

    fn coalesce_loaded(&mut self) {
        self.fit_never_accepted();
        self.split_oversized_batches();
        let before = self.pending_ops_len();
        if self.coalesce_unsent() > 0 {
            tracing::info!(
                before,
                after = self.pending_ops_len(),
                batches = self.pending.len(),
                "registry: compacted queued writes on load"
            );
        }
    }

    fn fit_never_accepted(&mut self) {
        let mut fitted: Vec<RowOp> = Vec::new();
        for batch in &mut self.pending {
            if !batch.ops.iter().any(|op| op_budget::never_accepted(op).is_some()) {
                continue;
            }
            let mut ops = Vec::with_capacity(batch.ops.len());
            for op in std::mem::take(&mut batch.ops) {
                let Some(bytes) = op_budget::never_accepted(&op) else {
                    ops.push(op);
                    continue;
                };
                tracing::warn!(
                    kind = %op.kind,
                    id = %op.id,
                    bytes,
                    limit = MAX_OP_BYTES,
                    batch = %batch.batch,
                    "registry: fitting a queued write the room refuses as too large"
                );
                fitted.push(op.clone());
                ops.extend(
                    op_budget::fit_op(op)
                        .into_iter()
                        .filter(|piece| op_budget::never_accepted(piece).is_none()),
                );
            }
            batch.ops = ops;
        }
        if fitted.is_empty() {
            return;
        }
        self.pending.retain(|b| !b.ops.is_empty());
        self.touch_ops(&fitted);
        self.generation += 1;
    }

    fn split_oversized_batches(&mut self) {
        if !self
            .pending
            .iter()
            .any(|b| !b.in_flight && op_budget::batch_too_big(&b.ops, MAX_OPS_PER_BATCH))
        {
            return;
        }
        for b in std::mem::take(&mut self.pending) {
            if b.in_flight || !op_budget::batch_too_big(&b.ops, MAX_OPS_PER_BATCH) {
                self.pending.push(b);
                continue;
            }
            let chunks = op_budget::chunk_groups(op_budget::split_pieces(b.ops), MAX_OPS_PER_BATCH);
            tracing::warn!(
                batch = %b.batch,
                into = chunks.len(),
                "registry: splitting a queued batch too big to send"
            );
            for ops in chunks {
                let batch = format!("b-{}", self.next_hlc());
                self.pending.push(PendingBatch {
                    batch,
                    ops,
                    in_flight: false,
                    over_https: false,
                    held: b.held,
                });
            }
        }
        self.generation += 1;
    }

    pub fn reject_batch(&mut self, batch: &str, reason: &str) -> bool {
        let Some(at) = self.pending.iter().position(|b| b.batch == batch) else {
            return false;
        };
        let refused = self.pending.remove(at);
        for op in &refused.ops {
            tracing::warn!(
                kind = %op.kind,
                id = %op.id,
                batch,
                reason,
                "registry: the room refused a queued write for good; dropped"
            );
        }
        self.touch_ops(&refused.ops);
        self.generation += 1;
        true
    }


    pub fn apply_state_since(
        &mut self,
        since: u64,
        seq: u64,
        full: bool,
        gc_floor: u64,
        rows: Vec<RegistryRow>,
    ) -> Option<StateOutcome> {
        if seq >= since && seq < self.server_seq {
            return None;
        }
        Some(self.apply_state(seq, full, gc_floor, rows))
    }

    pub fn apply_state(
        &mut self,
        seq: u64,
        full: bool,
        gc_floor: u64,
        rows: Vec<RegistryRow>,
    ) -> StateOutcome {
        self.generation += 1;
        if !full {
            for row in rows {
                self.put_authoritative(row);
            }
            self.server_seq = seq;
            self.gc_floor = gc_floor;
            return StateOutcome::Delta;
        }
        if seq < self.server_seq {
            let seed: Vec<RowOp> = self
                .authoritative
                .values()
                .flat_map(|m| m.values())
                .map(row_to_seed_op)
                .collect();
            for row in rows {
                self.store_authoritative(row);
            }
            self.server_seq = seq;
            self.gc_floor = gc_floor;
            if !seed.is_empty() {
                self.enqueue_ops(seed);
            }
            return StateOutcome::Reseeded;
        }
        let mut incoming: HashMap<String, HashMap<String, RegistryRow>> = HashMap::new();
        for mut row in rows {
            row.preserve_chat_parent(self.authoritative.get(&row.kind).and_then(|m| m.get(&row.id)));
            incoming
                .entry(row.kind.clone())
                .or_default()
                .insert(row.id.clone(), row);
        }
        let mut seed: Vec<RowOp> = Vec::new();
        for (kind, by_id) in &self.authoritative {
            for (id, row) in by_id {
                if !incoming.get(kind).is_some_and(|m| m.contains_key(id)) {
                    seed.push(row_to_seed_op(row));
                }
            }
        }
        self.authoritative = incoming;
        self.touch_everything();
        self.server_seq = seq;
        self.gc_floor = gc_floor;
        if seed.is_empty() {
            StateOutcome::Replaced
        } else {
            self.enqueue_ops(seed);
            StateOutcome::Reseeded
        }
    }

    #[must_use]
    pub fn apply_rows(&mut self, seq: u64, rows: Vec<RegistryRow>) -> bool {
        self.generation += 1;
        for row in rows {
            self.put_authoritative(row);
        }
        if seq > self.server_seq + 1 {
            return false;
        }
        if seq > self.server_seq {
            self.server_seq = seq;
        }
        true
    }

    pub fn ack_batch(&mut self, batch: &str, _seq: u64) -> bool {
        let before = self.pending.len();
        let acked: Vec<RowOp> = self
            .pending
            .iter()
            .filter(|b| b.batch == batch)
            .flat_map(|b| b.ops.iter().cloned())
            .collect();
        self.pending.retain(|b| b.batch != batch);
        self.touch_ops(&acked);
        if self.pending.len() != before {
            self.generation += 1;
            true
        } else {
            false
        }
    }

    pub fn take_pushable(&mut self) -> Vec<PendingBatch> {
        self.take_for(false)
    }

    /// [`Self::take_pushable`] for the HTTPS fallback: marked as its own,
    /// and up to the first batch the socket still has in flight.
    pub fn take_pushable_over_https(&mut self) -> Vec<PendingBatch> {
        self.take_for(true)
    }

    fn take_for(&mut self, https: bool) -> Vec<PendingBatch> {
        let mut out = Vec::new();
        // The rows of held batches ([`PendingBatch::held`]) and of the
        // batches waiting on them: a later batch writing one waits too.
        let mut waiting: HashSet<(String, String)> = HashSet::new();
        for batch in &mut self.pending {
            let waits = !waiting.is_empty()
                && batch
                    .ops
                    .iter()
                    .any(|op| waiting.contains(&(op.kind.clone(), op.id.clone())));
            if batch.held || waits {
                waiting.extend(batch.ops.iter().map(|op| (op.kind.clone(), op.id.clone())));
            }
            if batch.in_flight {
                if batch.over_https != https {
                    break;
                }
                continue;
            }
            if waits {
                continue;
            }
            batch.in_flight = true;
            batch.over_https = https;
            out.push(batch.clone());
        }
        out
    }

    pub fn mark_disconnected(&mut self) {
        for batch in &mut self.pending {
            if !batch.over_https {
                batch.in_flight = false;
            }
        }
    }

    /// The HTTPS fallback is done with what it took: whatever it didn't
    /// retire becomes pushable again, on either transport.
    pub fn release_https(&mut self) {
        for batch in &mut self.pending {
            if batch.over_https {
                batch.in_flight = false;
                batch.over_https = false;
            }
        }
    }

    /// The room refused `batch` without saying it is for good: keep it for a
    /// retry, and hold back the later writes to its rows until it is acked
    /// ([`PendingBatch::held`]). Returns whether it was pending.
    pub fn hold_batch(&mut self, batch: &str) -> bool {
        let Some(b) = self.pending.iter_mut().find(|b| b.batch == batch) else {
            return false;
        };
        if !b.held {
            b.held = true;
            self.generation += 1;
        }
        true
    }

    /// Whether `batch` is pending and held ([`Self::hold_batch`]): its ack
    /// frees the writes waiting on it.
    pub fn is_held(&self, batch: &str) -> bool {
        self.pending.iter().any(|b| b.batch == batch && b.held)
    }

    fn put_authoritative(&mut self, mut row: RegistryRow) {
        row.preserve_chat_parent(self.authoritative.get(&row.kind).and_then(|m| m.get(&row.id)));
        self.store_authoritative(row);
    }

    fn store_authoritative(&mut self, row: RegistryRow) {
        self.touch_row(&row.kind, &row.id);
        self.authoritative
            .entry(row.kind.clone())
            .or_default()
            .insert(row.id.clone(), row);
    }

    fn now_ms() -> i64 {
        Utc::now().timestamp_millis()
    }

    fn next_hlc(&mut self) -> String {
        let device = self.device_id.clone();
        self.clock.next(Self::now_ms(), &device)
    }

    fn enqueue_ops(&mut self, ops: Vec<RowOp>) {
        if ops.is_empty() {
            return;
        }
        self.touch_ops(&ops);
        if self.local_only {
            self.generation += 1;
            self.local_writes = true;
            for op in &ops {
                self.fold_op(op);
            }
            return;
        }
        let groups: Vec<Vec<RowOp>> = ops.into_iter().map(op_budget::fit_op).collect();
        self.generation += 1;
        for ops in op_budget::chunk_groups(groups, MAX_OPS_PER_BATCH) {
            let batch = format!("b-{}", self.next_hlc());
            self.pending.push(PendingBatch {
                batch,
                ops,
                in_flight: false,
                over_https: false,
                held: false,
            });
        }
        self.coalesce_unsent();
    }

    fn coalesce_unsent(&mut self) -> usize {
        let start = self
            .pending
            .iter()
            .rposition(|b| b.in_flight)
            .map_or(0, |i| i + 1);
        if self.pending.len().saturating_sub(start) < 2 {
            return 0;
        }
        let tail_ops: Vec<RowOp> = self.pending[start..]
            .iter()
            .flat_map(|b| b.ops.iter().cloned())
            .collect();
        let mut tail: Vec<(String, Vec<Option<RowOp>>, bool, bool)> = self
            .pending
            .split_off(start)
            .into_iter()
            .map(|b| (b.batch, b.ops.into_iter().map(Some).collect(), false, b.held))
            .collect();
        let mut last: HashMap<(String, String), ((usize, usize), bool)> = HashMap::new();
        let mut gating_chat: HashMap<String, (usize, usize)> = HashMap::new();
        let mut folded = 0;
        for bi in 0..tail.len() {
            for oi in 0..tail[bi].1.len() {
                let Some(op) = tail[bi].1[oi].as_ref() else {
                    continue;
                };
                let here = (bi, oi);
                let key = (op.kind.clone(), op.id.clone());
                let prev = last
                    .get(&key)
                    .and_then(|&(at, head)| Some((at, head, tail[at.0].1[at.1].as_ref()?)));
                let session = op.kind == KIND_SESSIONS;
                let head = session
                    && prev.is_none_or(|(_, _, p)| {
                        p.op == OpKind::Delete || session_signal(p) != session_signal(op)
                    });
                let merged = prev.and_then(|(at, prev_head, prev_op)| {
                    // A held batch keeps its op and id (it is what waits on
                    // the room), so nothing merges into or out of it.
                    let single = tail[bi].1.len() == 1
                        && tail[at.0].1.len() == 1
                        && !tail[bi].3
                        && !tail[at.0].3;
                    let may_move = if session {
                        !head && !prev_head && !gating_chat.get(&op.id).is_some_and(|&c| c > at)
                    } else if op.kind == KIND_CHATS && chat_gates_notifications(prev_op) {
                        !last
                            .get(&(KIND_SESSIONS.to_string(), op.id.clone()))
                            .is_some_and(|&(s, _)| s > at)
                    } else {
                        true
                    };
                    (single && may_move)
                        .then(|| coalesce_ops(prev_op, op))
                        .flatten()
                        .map(|merged| (at, merged))
                });
                if let Some((at, merged)) = merged {
                    tail[at.0].1[at.1] = None;
                    tail[bi].1[oi] = Some(merged);
                    tail[bi].2 = true;
                    folded += 1;
                }
                let op = tail[bi].1[oi].as_ref().expect("op stays live");
                if op.kind == KIND_CHATS && chat_gates_notifications(op) {
                    gating_chat.insert(op.id.clone(), here);
                }
                last.insert(key, (here, head));
            }
        }
        if folded == 0 {
            self.pending
                .extend(tail.into_iter().map(|(batch, ops, _, held)| PendingBatch {
                    batch,
                    ops: ops.into_iter().flatten().collect(),
                    in_flight: false,
                    over_https: false,
                    held,
                }));
            return 0;
        }
        for (batch, ops, gained, held) in tail {
            let ops: Vec<RowOp> = ops.into_iter().flatten().collect();
            if ops.is_empty() {
                continue;
            }
            let batch = if gained {
                format!("b-{}", self.next_hlc())
            } else {
                batch
            };
            self.pending.push(PendingBatch {
                batch,
                ops,
                in_flight: false,
                over_https: false,
                held,
            });
        }
        // Coalescing preserves the overlay. Its conservative cache invalidation
        // must not make all unsynced chats new deletion candidates again.
        for op in &tail_ops {
            self.cache_mut().touch(&op.kind, &op.id);
        }
        self.generation += 1;
        folded
    }

    fn write(&mut self, kind: &str, id: &str, op: OpKind, mut set: BTreeMap<String, Value>) {
        let mut clocks = None;
        if kind == KIND_CHATS && set.contains_key("archived") && !set.contains_key(CHAT_PARENT) {
            if let Some(clock) = self.overlay_row(kind, id)
                .and_then(|row| row.legacy_top_level_parent_clock().map(str::to_owned))
            {
                // Preserve the known null before an update destroys the legacy
                // evidence. Keep its create clock so real parent writes still win.
                set.insert(CHAT_PARENT.into(), Value::Null);
                clocks = Some(BTreeMap::from([(CHAT_PARENT.into(), clock)]));
            }
        }
        let hlc = self.next_hlc();
        self.enqueue_ops(vec![RowOp {
            kind: kind.to_string(),
            id: id.to_string(),
            op,
            set: Some(set),
            hlc,
            clocks,
        }]);
    }

    fn update_changed(
        &mut self,
        kind: &str,
        id: &str,
        set: BTreeMap<String, Value>,
        same: impl Fn(&str, &Value, &Value) -> bool,
    ) {
        let current = self.overlay_row(kind, id);
        let set: BTreeMap<String, Value> = set
            .into_iter()
            .filter(|(key, value)| {
                let now = current
                    .as_ref()
                    .and_then(|row| row.fields.get(key))
                    .unwrap_or(&Value::Null);
                !same(key, now, value)
            })
            .collect();
        if !set.is_empty() {
            self.write(kind, id, OpKind::Update, set);
        }
    }

    fn delete_row_ops(&mut self, keys: &[(&str, &str)]) {
        let hlc = self.next_hlc();
        let ops = keys
            .iter()
            .map(|(kind, id)| RowOp {
                kind: (*kind).to_string(),
                id: (*id).to_string(),
                op: OpKind::Delete,
                set: None,
                hlc: hlc.clone(),
                clocks: None,
            })
            .collect();
        self.enqueue_ops(ops);
    }

    fn pending_ops(&self) -> impl Iterator<Item = &RowOp> {
        self.pending.iter().flat_map(|b| &b.ops)
    }

    fn overlay_row_or_tombstone(&self, kind: &str, id: &str) -> Option<RegistryRow> {
        replay_row(
            self.authoritative.get(kind).and_then(|m| m.get(id)),
            self.pending_ops()
                .filter(|op| op.kind == kind && op.id == id),
        )
    }

    fn overlay_row(&self, kind: &str, id: &str) -> Option<RegistryRow> {
        overlay(
            self.authoritative.get(kind).and_then(|m| m.get(id)),
            self.pending_ops()
                .filter(|op| op.kind == kind && op.id == id),
        )
    }

    fn overlay_rows(&self, kind: &str) -> Vec<RegistryRow> {
        let authoritative = self.authoritative.get(kind);
        let mut ids: Vec<&str> = authoritative
            .map(|m| m.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let mut ops: HashMap<&str, Vec<&RowOp>> = HashMap::new();
        for op in self.pending_ops().filter(|op| op.kind == kind) {
            let row_ops = ops.entry(op.id.as_str()).or_default();
            if row_ops.is_empty() && !authoritative.is_some_and(|m| m.contains_key(&op.id)) {
                ids.push(&op.id);
            }
            row_ops.push(op);
        }
        ids.into_iter()
            .filter_map(|id| {
                overlay(
                    authoritative.and_then(|m| m.get(id)),
                    ops.get(id).into_iter().flatten().copied(),
                )
            })
            .collect()
    }

    fn parse_row<R: serde::de::DeserializeOwned, T>(
        &self,
        kind: &str,
        row: &RegistryRow,
        convert: fn(R) -> T,
    ) -> Option<T> {
        self.rows_parsed
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let value = Value::Object(row.fields.clone().into_iter().collect());
        match serde_json::from_value::<R>(value) {
            Ok(parsed) => Some(convert(parsed)),
            Err(err) => {
                tracing::warn!(kind, row = %row.id, error = %err, "skipping malformed registry row");
                None
            }
        }
    }

    fn read_cached<R, T>(&self, kind: &str, convert: fn(R) -> T) -> Vec<T>
    where
        R: serde::de::DeserializeOwned + 'static,
        T: Clone + Send + std::fmt::Debug + 'static,
    {
        let values = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .read(
                kind,
                std::any::TypeId::of::<(R, T)>(),
                || {
                    self.overlay_rows(kind)
                        .iter()
                        .filter_map(|row| {
                            self.parse_row(kind, row, convert).map(|v| (row.id.clone(), v))
                        })
                        .collect()
                },
                |id| {
                    self.overlay_row(kind, id)
                        .and_then(|row| self.parse_row(kind, &row, convert))
                },
            );
        #[cfg(test)]
        {
            let mut fresh: Vec<String> = self
                .overlay_rows(kind)
                .iter()
                .filter_map(|row| {
                    let value = Value::Object(row.fields.clone().into_iter().collect());
                    serde_json::from_value::<R>(value)
                        .ok()
                        .map(|parsed| format!("{:?}", convert(parsed)))
                })
                .collect();
            let mut cached: Vec<String> = values.iter().map(|v| format!("{v:?}")).collect();
            fresh.sort();
            cached.sort();
            assert!(
                fresh == cached,
                "registry read cache for {kind} is stale: a mutation didn't record its rows"
            );
        }
        values
    }

    fn row_exists(&self, kind: &str, id: &str) -> bool {
        self.overlay_row(kind, id).is_some()
    }

    pub fn upsert_device(&mut self, device: &Device) -> Result<(), DocError> {
        let set = fields([
            ("id", json!(device.id)),
            ("name", json!(device.name)),
            ("platform", json!(device.platform)),
            ("lastSeenAt", opt_ms(device.last_seen_at)),
            ("createdAt", opt_ms(device.created_at)),
            ("version", opt_str(device.version.as_deref())),
            (
                "cursorSdkVersion",
                opt_str(device.cursor_sdk_version.as_deref()),
            ),
            ("cursorSdkEngineVersion", opt_str(device.version.as_deref())),
            ("capabilities", json!(device.capabilities)),
        ]);
        self.write(KIND_DEVICES, &device.id.clone(), OpKind::Upsert, set);
        Ok(())
    }

    pub fn rename_device(&mut self, device_id: &str, name: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        self.write(
            KIND_DEVICES,
            device_id,
            OpKind::Update,
            fields([("name", json!(name))]),
        );
        Ok(true)
    }

    pub fn delete_device(&mut self, device_id: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        self.delete_row_ops(&[(KIND_DEVICES, device_id)]);
        Ok(true)
    }

    pub fn set_device_last_seen(
        &mut self,
        device_id: &str,
        at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_DEVICES, device_id) {
            return Ok(false);
        }
        self.write(
            KIND_DEVICES,
            device_id,
            OpKind::Update,
            fields([("lastSeenAt", json!(at.timestamp_millis()))]),
        );
        Ok(true)
    }

    pub fn device_deleted(&self, id: &str) -> bool {
        self.overlay_row_or_tombstone(KIND_DEVICES, id)
            .is_some_and(|r| r.deleted)
    }

    pub fn chat_deleted(&self, chat_id: &str) -> bool {
        self.overlay_row_or_tombstone(KIND_CHATS, chat_id)
            .is_some_and(|r| r.deleted)
    }

    /// Drain deletion evidence for the workspace's cleanup follower. Replays
    /// pending operations once for the changed IDs, including coalesced creates
    /// and deletes. The first call also discovers persisted tombstones.
    pub fn take_deleted_chat_ids(&mut self) -> Vec<String> {
        let changed = self.deletion_changes.replace(HashSet::new());
        if changed.as_ref().is_some_and(HashSet::is_empty) {
            return Vec::new();
        }
        let full_scan = changed.is_none();
        let authoritative = self.authoritative.get(KIND_CHATS);
        let mut ids = changed.unwrap_or_else(|| {
            authoritative.map(|rows| rows.keys().cloned().collect()).unwrap_or_default()
        });
        let mut ops: HashMap<&str, Vec<&RowOp>> = HashMap::new();
        for op in self.pending_ops().filter(|op| op.kind == KIND_CHATS) {
            if full_scan || ids.contains(&op.id) {
                ops.entry(&op.id).or_default().push(op);
            }
        }
        ids.extend(ops.keys().map(|id| (*id).to_owned()));
        ids.into_iter().filter(|id| {
            replay_row(
                authoritative.and_then(|rows| rows.get(id)),
                ops.get(id.as_str()).into_iter().flatten().copied(),
            ).is_some_and(|row| row.deleted)
        }).collect()
    }

    pub fn read_devices(&self) -> Result<Vec<Device>, DocError> {
        let mut devices: Vec<Device> = self
            .read_cached::<crate::workspace::RawDevice, Device>(KIND_DEVICES, Device::from);
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(devices)
    }

    pub fn upsert_space(&mut self, space: &Space) -> Result<(), DocError> {
        let set = fields([
            ("id", json!(space.id)),
            ("deviceId", json!(space.device_id)),
            ("path", json!(space.path)),
            ("name", opt_str(space.name.as_deref())),
            ("gitDetected", json!(space.git_detected)),
            ("gitCheckedAt", opt_ms(space.git_checked_at)),
            ("checkoutId", opt_str(space.checkout_id.as_deref())),
            ("repositoryId", opt_str(space.repository_id.as_deref())),
            ("githubRepo", opt_str(space.github_repo.as_deref())),
            ("createdByChatId", opt_str(space.created_by_chat_id.as_deref())),
            ("createdAt", json!(space.created_at.timestamp_millis())),
        ]);
        let mut set = set;
        if let Some(icon) = &space.icon {
            set.insert("icon".into(), json!(icon));
        }
        self.write(KIND_SPACES, &space.id.clone(), OpKind::Upsert, set);
        Ok(())
    }

    pub fn space(&self, space_id: &str) -> Result<Option<Space>, DocError> {
        Ok(self.space_with_look(space_id))
    }

    pub fn read_spaces(&self) -> Result<Vec<Space>, DocError> {
        Ok(self.spaces_with_looks())
    }

    pub fn rename_space(&mut self, space_id: &str, name: Option<&str>) -> Result<bool, DocError> {
        Ok(self.write_look_field(space_id, "name", opt_str(name)))
    }

    pub fn set_space_icon(&mut self, space_id: &str, icon: Option<&zeron_proto::SpaceIcon>) -> Result<bool, DocError> {
        let value = icon.map_or(Value::Null, |icon| json!(icon));
        Ok(self.write_look_field(space_id, "icon", value))
    }

    pub fn set_space_git(
        &mut self,
        space_id: &str,
        detected: bool,
        checkout_id: Option<&str>,
        repository_id: Option<&str>,
        github_repo: Option<&str>,
        checked_at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_SPACES, space_id) {
            return Ok(false);
        }
        self.write(
            KIND_SPACES,
            space_id,
            OpKind::Update,
            fields([
                ("gitDetected", json!(detected)),
                ("checkoutId", opt_str(checkout_id)),
                ("repositoryId", opt_str(repository_id)),
                ("githubRepo", opt_str(github_repo)),
                ("gitCheckedAt", json!(checked_at.timestamp_millis())),
            ]),
        );
        Ok(true)
    }

    pub fn delete_space(&mut self, space_id: &str) -> Result<DeletedSpace, DocError> {
        let existed = self.row_exists(KIND_SPACES, space_id);
        let chat_ids: Vec<String> = self
            .read_chats()?
            .into_iter()
            .filter(|c| c.space_id.as_deref() == Some(space_id))
            .map(|c| c.id)
            .collect();
        let mut keys: Vec<(&str, &str)> = Vec::with_capacity(chat_ids.len() * 2 + 1);
        for chat_id in &chat_ids {
            keys.push((KIND_CHATS, chat_id));
            keys.push((KIND_SESSIONS, chat_id));
        }
        keys.push((KIND_SPACES, space_id));
        self.delete_row_ops(&keys);
        Ok(DeletedSpace { existed, chat_ids })
    }

    pub fn upsert_chat(&mut self, chat: &Chat) -> Result<(), DocError> {
        self.write_chat(chat, false)
    }

    pub fn chat_id_used(&self, id: &str) -> bool {
        [KIND_CHATS, KIND_SESSIONS].iter().any(|kind| {
            self.overlay_row_or_tombstone(kind, id).is_some()
        })
    }

    pub fn insert_history_chat(&mut self, chat: &Chat) -> Result<bool, DocError> {
        if self.chat_id_used(&chat.id) {
            return Ok(false);
        }
        self.write_chat(chat, chat.parent_chat_id.is_none())?;
        Ok(true)
    }

    fn write_chat(&mut self, chat: &Chat, branch: bool) -> Result<(), DocError> {
        let config = match &chat.config {
            Some(config) => serde_json::to_value(config)?,
            None => Value::Null,
        };
        let mut set = fields([
            ("id", json!(chat.id)),
            ("deviceId", json!(chat.device_id)),
            ("title", opt_str(chat.title.as_deref())),
            ("archived", json!(chat.archived)),
            ("cwd", opt_str(chat.cwd.as_deref())),
            ("branch", opt_str(chat.branch.as_deref())),
            ("checkoutId", opt_str(chat.checkout_id.as_deref())),
            (
                "sourceContext",
                chat.source_context
                    .as_ref()
                    .map(serde_json::to_value)
                    .transpose()?
                    .unwrap_or(Value::Null),
            ),
            ("config", config),
            (
                "lastMessagePreview",
                opt_str(chat.last_message_preview.as_deref()),
            ),
            ("lastMessageAt", opt_ms(chat.last_message_at)),
            ("createdAt", json!(chat.created_at.timestamp_millis())),
            (
                "harnessSessionId",
                opt_str(chat.harness_session_id.as_deref()),
            ),
            (
                "harnessSessionCwd",
                opt_str(chat.harness_session_cwd.as_deref()),
            ),
            (
                "harnessSessionHarness",
                opt_str(chat.harness_session_harness.as_deref()),
            ),
            ("spaceId", opt_str(chat.space_id.as_deref())),
            ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
            ("lastSeenAt", opt_ms(chat.last_seen_at)),
            (
                "roomGen",
                chat.room_gen.map(|g| json!(g)).unwrap_or(Value::Null),
            ),
            ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
            ("childKind", opt_str(chat.child_kind.map(zeron_proto::ChildKind::as_str))),
        ]);
        if branch {
            set.insert("branchTitleSeed".into(), json!(true));
        }
        self.write(KIND_CHATS, &chat.id, OpKind::Upsert, set);
        Ok(())
    }

    pub fn claim_chat(
        &mut self,
        chat_id: &str,
        cwd: Option<&str>,
        space_id: Option<&str>,
        created_at: DateTime<Utc>,
    ) {
        if self.overlay_row_or_tombstone(KIND_CHATS, chat_id).is_some() {
            return;
        }
        let mut set = fields([
            ("id", json!(chat_id)),
            ("deviceId", json!(self.device_id())),
            ("createdAt", json!(created_at.timestamp_millis())),
            // A claim has no authority to write the parent field (even null).
            // The actual create may carry an older clock and still resolves it.
            (CHAT_PARENT_CLAIM, json!(true)),
        ]);
        if let Some(cwd) = cwd {
            set.insert("cwd".into(), json!(cwd));
        }
        if let Some(space_id) = space_id {
            set.insert("spaceId".into(), json!(space_id));
        }
        self.write(KIND_CHATS, chat_id, OpKind::Upsert, set);
    }

    pub fn set_chat_seen(&mut self, chat_id: &str, at: DateTime<Utc>) -> Result<bool, DocError> {
        let Some(row) = self.overlay_row(KIND_CHATS, chat_id) else {
            return Ok(false);
        };
        let current = row.fields.get("lastSeenAt").and_then(Value::as_i64);
        if current.is_some_and(|ms| ms >= at.timestamp_millis()) {
            return Ok(true);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("lastSeenAt", json!(at.timestamp_millis()))]),
        );
        Ok(true)
    }

    pub fn set_chat_sleep(
        &mut self,
        chat_id: &str,
        until: Option<DateTime<Utc>>,
        at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([
                ("sleepUntil", json!(until.map(|t| t.timestamp_millis()))),
                ("sleptAt", json!(until.map(|_| at.timestamp_millis()))),
                ("sleepWokeAt", Value::Null),
            ]),
        );
        Ok(true)
    }

    pub fn wake_chat(&mut self, chat_id: &str, at: DateTime<Utc>) -> Result<bool, DocError> {
        let Some(sleep) = self.chat(chat_id)?.and_then(|c| c.sleep) else {
            return Ok(false);
        };
        if sleep.woke_at.is_some() || sleep.until <= at {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("sleepWokeAt", json!(at.timestamp_millis()))]),
        );
        Ok(true)
    }

    pub fn chat(&self, chat_id: &str) -> Result<Option<Chat>, DocError> {
        Ok(self
            .overlay_row(KIND_CHATS, chat_id)
            .and_then(|row| row_to::<crate::workspace::RawChat>(&row))
            .map(Chat::from))
    }

    pub fn chat_parent_unknown(&self, chat_id: &str) -> bool {
        // A real parent write, including null, resolves even a marked claim.
        // Unmarked legacy rows still fail closed without a create witness.
        self.overlay_row(KIND_CHATS, chat_id).is_some_and(|row| {
            row.lacks_chat_parent_decision() && row.legacy_top_level_parent_clock().is_none()
        })
    }

    pub fn read_chats(&self) -> Result<Vec<Chat>, DocError> {
        let mut chats: Vec<Chat> = self
            .read_cached::<crate::workspace::RawChat, Chat>(KIND_CHATS, Chat::from);
        chats.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(chats)
    }

    pub fn chat_needs_title(&self, chat_id: &str) -> bool {
        self.overlay_row(KIND_CHATS, chat_id).is_some_and(|row| {
            // The seed and the inherited title share one write. Any later title write,
            // including an identical manual rename from an older client, ends eligibility.
            row.fields.get("title").and_then(Value::as_str).is_none_or(|t| t.trim().is_empty())
                || row.clocks.get("branchTitleSeed").is_some_and(|seed| {
                    row.clocks.get("title") == Some(seed)
                })
        })
    }

    pub fn rename_chat(&mut self, chat_id: &str, title: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("title", json!(title))]),
        );
        Ok(true)
    }

    pub fn set_chat_archived(&mut self, chat_id: &str, archived: bool) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("archived", json!(archived))]),
        );
        Ok(true)
    }

    pub fn set_chat_activity(
        &mut self,
        chat_id: &str,
        last_message_at: Option<i64>,
        created_at: Option<i64>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        let mut set = BTreeMap::new();
        if let Some(ms) = last_message_at {
            set.insert("lastMessageAt".to_string(), json!(ms));
        }
        if let Some(ms) = created_at {
            set.insert("createdAt".to_string(), json!(ms));
        }
        if !set.is_empty() {
            self.write(KIND_CHATS, chat_id, OpKind::Update, set);
        }
        Ok(true)
    }

    /// Names a Child chat's new Parent chat, and nothing else: a deleted or
    /// unknown chat is left alone rather than written back.
    pub fn set_chat_parent(&mut self, chat_id: &str, parent_chat_id: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) || self.chat_deleted(chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([(CHAT_PARENT, json!(parent_chat_id))]),
            same_value,
        );
        Ok(true)
    }

    pub fn set_chat_host(&mut self, chat_id: &str, device_id: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("deviceId", json!(device_id))]),
        );
        Ok(true)
    }

    pub fn set_chat_room_gen(&mut self, chat_id: &str, room_gen: u32) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([("roomGen", json!(room_gen))]),
            same_value,
        );
        Ok(true)
    }

    pub fn set_chat_branch(&mut self, chat_id: &str, branch: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([("branch", json!(branch))]),
            same_value,
        );
        Ok(true)
    }

    pub fn set_chat_source_context(
        &mut self,
        chat_id: &str,
        context: &zeron_proto::ConversationSourceContext,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([
                ("sourceContext", serde_json::to_value(context)?),
                ("branch", json!(context.branch)),
                ("checkoutId", json!(context.checkout_id)),
            ]),
            |key, now, next| {
                if key != "sourceContext" {
                    return now == next;
                }
                let observed = |value: &Value| {
                    let mut value = value.clone();
                    if let Some(map) = value.as_object_mut() {
                        map.remove("observedAt");
                    }
                    value
                };
                observed(now) == observed(next)
            },
        );
        Ok(true)
    }

    pub fn set_chat_cwd(&mut self, chat_id: &str, cwd: &str) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(KIND_CHATS, chat_id, fields([("cwd", json!(cwd))]), same_value);
        Ok(true)
    }

    pub fn set_chat_checkout(
        &mut self,
        chat_id: &str,
        checkout_id: &str,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([("checkoutId", json!(checkout_id))]),
            same_value,
        );
        Ok(true)
    }

    pub fn set_chat_config(
        &mut self,
        chat_id: &str,
        config: &ChatConfig,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        let value = serde_json::to_value(config)?;
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([("config", value)]),
        );
        Ok(true)
    }

    pub fn set_chat_harness_session(
        &mut self,
        chat_id: &str,
        session_id: &str,
        cwd: &str,
        harness: Option<&str>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.update_changed(
            KIND_CHATS,
            chat_id,
            fields([
                ("harnessSessionId", json!(session_id)),
                ("harnessSessionCwd", json!(cwd)),
                ("harnessSessionHarness", opt_str(harness)),
            ]),
            same_value,
        );
        Ok(true)
    }

    pub fn set_chat_last_message(
        &mut self,
        chat_id: &str,
        preview: &str,
        at: DateTime<Utc>,
    ) -> Result<bool, DocError> {
        if !self.row_exists(KIND_CHATS, chat_id) {
            return Ok(false);
        }
        self.write(
            KIND_CHATS,
            chat_id,
            OpKind::Update,
            fields([
                ("lastMessagePreview", json!(preview)),
                ("lastMessageAt", json!(at.timestamp_millis())),
            ]),
        );
        Ok(true)
    }

    pub fn delete_chat(&mut self, chat_id: &str) -> Result<bool, DocError> {
        let existed = self.row_exists(KIND_CHATS, chat_id);
        self.delete_row_ops(&[(KIND_CHATS, chat_id), (KIND_SESSIONS, chat_id)]);
        Ok(existed)
    }

    pub fn upsert_session(&mut self, session: &Session) -> Result<(), DocError> {
        let set = fields([
            ("chatId", json!(session.chat_id)),
            ("deviceId", json!(session.device_id)),
            ("status", serde_json::to_value(session.status)?),
            ("lastCompletedTurn", json!(session.last_completed_turn)),
            ("lastTurnOutcome", json!(session.last_turn_outcome)),
            (
                "terminalActivity",
                serde_json::to_value(&session.terminal_activity)?,
            ),
            ("startedAt", opt_ms(session.started_at)),
            ("updatedAt", json!(session.updated_at.timestamp_millis())),
            ("runningSubagents", json!(session.running_subagents)),
            (
                "backgroundTasks",
                serde_json::to_value(synced_background_tasks(&session.background_tasks))?,
            ),
            (
                "waiting",
                serde_json::to_value(session.waiting.as_ref().map(synced_waiting))?,
            ),
            ("blockedOnWait", json!(session.blocked_on_wait)),
        ]);
        self.write(KIND_SESSIONS, &session.chat_id.clone(), OpKind::Upsert, set);
        Ok(())
    }

    pub fn read_sessions(&self) -> Result<Vec<Session>, DocError> {
        let mut sessions: Vec<Session> = self
            .read_cached::<crate::workspace::RawSession, Session>(KIND_SESSIONS, Session::from);
        sessions.sort_by(|a, b| a.chat_id.cmp(&b.chat_id));
        Ok(sessions)
    }

    pub fn sidebar_preferences(&self) -> Option<SidebarPreferences> {
        self.sidebar_pins_initialized().then(|| SidebarPreferences {
            sections: self.sidebar_sections(),
            pinned_session_ids: self
                .ordered_sidebar_pins()
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        })
    }

    pub fn reconcile_sidebar_pins(&mut self, authoritative: bool) -> Result<bool, DocError> {
        if !authoritative {
            return Ok(false);
        }
        let chats = self.read_chats()?;
        self.reconcile_sidebar_pins_with(authoritative, chats.iter().map(|c| c.id.as_str()))
    }

    pub fn reconcile_sidebar_pins_with<'a>(
        &mut self,
        authoritative: bool,
        chat_ids: impl Iterator<Item = &'a str>,
    ) -> Result<bool, DocError> {
        if !authoritative {
            return Ok(false);
        }
        let initialized = self.sidebar_pins_initialized();
        self.initialize_sidebar_pins();
        let known: std::collections::HashSet<String> = chat_ids.map(str::to_owned).collect();
        let removed: Vec<_> = self
            .ordered_sidebar_pins()
            .into_iter()
            .filter(|(id, _)| !known.contains(id))
            .collect();
        for (id, _) in &removed {
            self.change_sidebar_pin(&zeron_proto::SidebarPinChange::Unpin {
                session_id: id.clone(),
            })?;
        }
        Ok(!initialized || !removed.is_empty())
    }

    pub fn read_all(&self) -> Result<WorkspaceState, DocError> {
        Ok(WorkspaceState {
            devices: self.read_devices()?,
            spaces: self.read_spaces()?,
            chats: self.read_chats()?,
            sessions: self.read_sessions()?,
        })
    }

    pub fn seed_from_workspace(&mut self, state: &WorkspaceState) -> Result<usize, DocError> {
        let mut ops: Vec<RowOp> = Vec::new();
        let mut seed = |kind: &str, id: &str, ms: i64, set: BTreeMap<String, Value>| {
            ops.push(RowOp {
                kind: kind.to_string(),
                id: id.to_string(),
                op: OpKind::Upsert,
                set: Some(set),
                hlc: encode_hlc(ms.max(1), 0, "migration"),
                clocks: None,
            });
        };
        for device in &state.devices {
            let ms = newest(&[device.last_seen_at, device.created_at]);
            seed(
                KIND_DEVICES,
                &device.id,
                ms,
                fields([
                    ("id", json!(device.id)),
                    ("name", json!(device.name)),
                    ("platform", json!(device.platform)),
                    ("lastSeenAt", opt_ms(device.last_seen_at)),
                    ("createdAt", opt_ms(device.created_at)),
                    ("version", opt_str(device.version.as_deref())),
                    (
                        "cursorSdkVersion",
                        opt_str(device.cursor_sdk_version.as_deref()),
                    ),
                    ("cursorSdkEngineVersion", opt_str(device.version.as_deref())),
                    ("capabilities", json!(device.capabilities)),
                ]),
            );
        }
        for space in &state.spaces {
            let ms = newest(&[space.git_checked_at, Some(space.created_at)]);
            seed(
                KIND_SPACES,
                &space.id,
                ms,
                fields([
                    ("id", json!(space.id)),
                    ("deviceId", json!(space.device_id)),
                    ("path", json!(space.path)),
                    ("name", opt_str(space.name.as_deref())),
                    ("gitDetected", json!(space.git_detected)),
                    ("gitCheckedAt", opt_ms(space.git_checked_at)),
                    ("checkoutId", opt_str(space.checkout_id.as_deref())),
                    ("repositoryId", opt_str(space.repository_id.as_deref())),
                    ("githubRepo", opt_str(space.github_repo.as_deref())),
                    ("createdByChatId", opt_str(space.created_by_chat_id.as_deref())),
                    ("createdAt", json!(space.created_at.timestamp_millis())),
                ]),
            );
        }
        for chat in &state.chats {
            let ms = newest(&[
                chat.last_message_at,
                chat.last_seen_at,
                Some(chat.created_at),
            ]);
            let config = match &chat.config {
                Some(config) => serde_json::to_value(config)?,
                None => Value::Null,
            };
            seed(
                KIND_CHATS,
                &chat.id,
                ms,
                fields([
                    ("id", json!(chat.id)),
                    ("deviceId", json!(chat.device_id)),
                    ("title", opt_str(chat.title.as_deref())),
                    ("archived", json!(chat.archived)),
                    ("cwd", opt_str(chat.cwd.as_deref())),
                    ("branch", opt_str(chat.branch.as_deref())),
                    ("checkoutId", opt_str(chat.checkout_id.as_deref())),
                    ("config", config),
                    (
                        "lastMessagePreview",
                        opt_str(chat.last_message_preview.as_deref()),
                    ),
                    ("lastMessageAt", opt_ms(chat.last_message_at)),
                    ("createdAt", json!(chat.created_at.timestamp_millis())),
                    (
                        "harnessSessionId",
                        opt_str(chat.harness_session_id.as_deref()),
                    ),
                    (
                        "harnessSessionCwd",
                        opt_str(chat.harness_session_cwd.as_deref()),
                    ),
                    (
                        "harnessSessionHarness",
                        opt_str(chat.harness_session_harness.as_deref()),
                    ),
                    ("spaceId", opt_str(chat.space_id.as_deref())),
                    ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
                    ("lastSeenAt", opt_ms(chat.last_seen_at)),
                    ("parentChatId", opt_str(chat.parent_chat_id.as_deref())),
                    ("childKind", opt_str(chat.child_kind.map(zeron_proto::ChildKind::as_str))),
                ]),
            );
        }
        for session in &state.sessions {
            let ms = newest(&[Some(session.updated_at), session.started_at]);
            seed(
                KIND_SESSIONS,
                &session.chat_id,
                ms,
                fields([
                    ("chatId", json!(session.chat_id)),
                    ("deviceId", json!(session.device_id)),
                    ("status", serde_json::to_value(session.status)?),
                    ("lastCompletedTurn", json!(session.last_completed_turn)),
                    ("lastTurnOutcome", json!(session.last_turn_outcome)),
                    (
                        "terminalActivity",
                        serde_json::to_value(&session.terminal_activity)?,
                    ),
                    ("startedAt", opt_ms(session.started_at)),
                    ("updatedAt", json!(session.updated_at.timestamp_millis())),
                    ("runningSubagents", json!(session.running_subagents)),
                ]),
            );
        }
        let count = ops.len();
        for chunk in ops.chunks(400) {
            self.enqueue_ops(chunk.to_vec());
        }
        Ok(count)
    }
}

fn overlay<'a>(
    base: Option<&RegistryRow>,
    ops: impl IntoIterator<Item = &'a RowOp>,
) -> Option<RegistryRow> {
    replay_row(base, ops).filter(|r| !r.deleted)
}

fn replay_row<'a>(
    base: Option<&RegistryRow>,
    ops: impl IntoIterator<Item = &'a RowOp>,
) -> Option<RegistryRow> {
    let mut row = base.cloned();
    for op in ops {
        let (next, _) = apply_op(row.as_ref(), op);
        if let Some(mut next) = next {
            next.preserve_chat_parent(row.as_ref());
            row = Some(next);
        }
    }
    row
}


pub const SYNCED_TASK_COMMAND_BYTES: usize = 512;
pub const SYNCED_TASK_DESCRIPTION_BYTES: usize = 256;

fn synced_background_tasks(tasks: &[zeron_proto::BackgroundTask]) -> Vec<zeron_proto::BackgroundTask> {
    tasks
        .iter()
        .map(|task| {
            let mut task = task.clone();
            task.description = task
                .description
                .filter(|d| *d != task.command)
                .map(|d| op_budget::cut_str(&d, SYNCED_TASK_DESCRIPTION_BYTES));
            task.command = op_budget::cut_str(&task.command, SYNCED_TASK_COMMAND_BYTES);
            task
        })
        .collect()
}

pub const SYNCED_WAITING_LABEL_BYTES: usize = SYNCED_TASK_COMMAND_BYTES;

fn synced_waiting(waiting: &zeron_proto::SessionWaiting) -> zeron_proto::SessionWaiting {
    let mut waiting = waiting.clone();
    for on in &mut waiting.on {
        on.label = op_budget::cut_str(&on.label, SYNCED_WAITING_LABEL_BYTES);
    }
    waiting
}

fn fields<const N: usize>(entries: [(&str, Value); N]) -> BTreeMap<String, Value> {
    entries
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

fn same_value(_key: &str, now: &Value, next: &Value) -> bool {
    now == next
}

fn opt_str(value: Option<&str>) -> Value {
    match value {
        Some(v) => json!(v),
        None => Value::Null,
    }
}

fn opt_ms(value: Option<DateTime<Utc>>) -> Value {
    match value {
        Some(at) => json!(at.timestamp_millis()),
        None => Value::Null,
    }
}

fn newest(candidates: &[Option<DateTime<Utc>>]) -> i64 {
    candidates
        .iter()
        .flatten()
        .map(|at| at.timestamp_millis())
        .max()
        .unwrap_or(1)
}

fn row_to<T: serde::de::DeserializeOwned>(row: &RegistryRow) -> Option<T> {
    let value = Value::Object(row.fields.clone().into_iter().collect());
    match serde_json::from_value::<T>(value) {
        Ok(parsed) => Some(parsed),
        Err(err) => {
            tracing::warn!(kind = %row.kind, row = %row.id, error = %err, "skipping malformed registry row");
            None
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reseed_tests {
    use super::*;

    #[test]
    fn reseeding_preserves_explicit_null_clocks_and_known_top_level_parents() {
        let mut local = RegistryDoc::new("device");
        local.set_local_only(true);
        local.claim_chat("complete", None, None, Utc::now());
        let chat = local.chat("complete").unwrap().unwrap();
        local.upsert_chat(&chat).unwrap();
        let original = local.overlay_row(KIND_CHATS, "complete").unwrap();
        assert!(!local.chat_parent_unknown("complete"));
        assert!(!original.fields.contains_key("parentChatId"));
        assert!(original.clocks.contains_key("parentChatId"));

        // Going online uses the same seed operation as a missing server row.
        local.set_local_only(false);
        let seed = local.take_pushable().pop().unwrap().ops.pop().unwrap();
        let (seeded, _) = apply_op(None, &seed);
        let seeded = seeded.unwrap();
        assert_eq!(seeded.fields, original.fields);
        assert_eq!(seeded.clocks, original.clocks);
        let stale_parent = RowOp {
            set: Some(fields([("parentChatId", json!("stale-parent"))])),
            hlc: encode_hlc(1, 0, "stale"),
            clocks: None,
            ..seed
        };
        assert!(!apply_op(Some(&seeded), &stale_parent).1);
        let mut remote = RegistryDoc::new("remote");
        remote.apply_state(1, true, 0, vec![seeded]);
        let restored = RegistryDoc::from_bytes(&remote.to_bytes().unwrap(), "remote").unwrap();
        assert!(!restored.chat_parent_unknown("complete"));
    }

    #[test]
    fn old_field_only_seeds_distinguish_complete_creates_from_updated_claims() {
        let mut local = RegistryDoc::new("device");
        local.set_local_only(true);
        local.claim_chat("complete", None, None, Utc::now());
        let chat = local.chat("complete").unwrap().unwrap();
        local.upsert_chat(&chat).unwrap();
        local.claim_chat("claimed", Some("/tmp"), Some("space"), Utc::now());
        let claim = local.overlay_row(KIND_CHATS, "claimed").unwrap();
        assert!(claim.has_current_parent_claim());
        assert!(!claim.clocks.contains_key(CHAT_PARENT));
        local.rename_chat("claimed", "Named placeholder").unwrap();
        local.set_chat_archived("claimed", false).unwrap();

        let rows = ["complete", "claimed"].map(|id| {
            let row = local.overlay_row(KIND_CHATS, id).unwrap();
            let mut seed = row_to_seed_op(&row);
            // Older seed writers sent clocks for nulls without their writes;
            // the server applies only fields present in set.
            seed.set = Some(row.fields);
            apply_op(None, &seed).0.unwrap()
        });
        assert!(rows.iter().all(|row| !row.clocks.contains_key("parentChatId")));
        let mut remote = RegistryDoc::new("remote");
        remote.apply_state(1, true, 0, rows.clone().into());
        let saved = remote.to_bytes().unwrap();
        for local_only in [false, true] {
            let mut restored = RegistryDoc::from_bytes(&saved, "remote").unwrap();
            restored.set_local_only(local_only);
            assert!(!restored.chat_parent_unknown("complete"));
            assert!(restored.chat_parent_unknown("claimed"));
            for archived in [true, false] {
                for id in ["complete", "claimed"] {
                    restored.set_chat_archived(id, archived).unwrap();
                }
                assert!(!restored.chat_parent_unknown("complete"));
                assert!(restored.chat_parent_unknown("claimed"));
            }
            let complete = restored.overlay_row(KIND_CHATS, "complete").unwrap();
            assert_eq!(complete.clocks.get("parentChatId"), rows[0].clocks.get("id"));
            assert_ne!(complete.clocks.get("archived"), complete.clocks.get("id"));
            restored = RegistryDoc::from_bytes(&restored.to_bytes().unwrap(), "remote").unwrap();
            assert!(!restored.chat_parent_unknown("complete"));
            assert!(restored.chat_parent_unknown("claimed"));
            restored.set_local_only(false);

            // Replay the actual outgoing updates (or local-only reseeds) on
            // the old server rows, then load their authoritative sync result.
            let mut synced = rows.clone();
            for batch in restored.take_pushable() {
                for op in batch.ops {
                    let row = synced.iter_mut().find(|row| row.id == op.id).unwrap();
                    *row = apply_op(Some(row), &op).0.unwrap();
                }
                restored.ack_batch(&batch.batch, 2);
            }
            restored.apply_state(2, true, 0, synced.into());
            restored = RegistryDoc::from_bytes(&restored.to_bytes().unwrap(), "remote").unwrap();
            assert!(!restored.chat_parent_unknown("complete"));
            assert!(restored.chat_parent_unknown("claimed"));
            assert!(!restored.chat("complete").unwrap().unwrap().archived);
        }

        // A repaired null retains the old create clock: even if a real parent
        // arrives before the archive update, the repair cannot erase it.
        let mut restored = RegistryDoc::from_bytes(&saved, "remote").unwrap();
        restored.set_chat_archived("complete", true).unwrap();
        let archive = restored.take_pushable().pop().unwrap().ops.pop().unwrap();
        let parent = RowOp {
            set: Some(fields([("parentChatId", json!("real-parent"))])),
            clocks: None,
            ..archive.clone()
        };
        for ops in [[&archive, &parent], [&parent, &archive]] {
            let row = apply_op(Some(&rows[0]), ops[0]).0.unwrap();
            let row = apply_op(Some(&row), ops[1]).0.unwrap();
            assert_eq!(row.fields.get("parentChatId"), Some(&json!("real-parent")));
        }

        // An explicit parent in the outgoing write must also stay untouched.
        let mut restored = RegistryDoc::from_bytes(&saved, "remote").unwrap();
        restored.write(KIND_CHATS, "complete", OpKind::Update, fields([
            ("parentChatId", json!("real-parent")),
            ("archived", json!(true)),
        ]));
        assert_eq!(restored.chat("complete").unwrap().unwrap().parent_chat_id.as_deref(), Some("real-parent"));
    }

    fn legacy_chat_op(id: &str, op: OpKind, ms: i64, set: BTreeMap<String, Value>) -> RowOp {
        RowOp {
            kind: KIND_CHATS.into(),
            id: id.into(),
            op,
            set: Some(set),
            hlc: encode_hlc(ms, 0, "old-peer"),
            clocks: None,
        }
    }

    #[test]
    fn old_peer_archive_and_restore_preserve_a_previously_seen_sparse_create() {
        let seed = legacy_chat_op("sparse", OpKind::Upsert, 1, fields([
            ("id", json!("sparse")),
            ("deviceId", json!("host")),
            ("createdAt", json!(1)),
            ("archived", json!(false)),
        ]));
        let original = apply_op(None, &seed).0.unwrap();
        let archive = legacy_chat_op("sparse", OpKind::Update, 2, fields([("archived", json!(true))]));
        let archived = apply_op(Some(&original), &archive).0.unwrap();
        let restore = legacy_chat_op("sparse", OpKind::Update, 3, fields([("archived", json!(false))]));
        let restored = apply_op(Some(&archived), &restore).0.unwrap();
        assert!(archived.legacy_top_level_parent_clock().is_none());
        assert!(!restored.clocks.contains_key(CHAT_PARENT));

        // The same event can arrive as a push, a delta, or a full snapshot.
        for delivery in 0..3 {
            let mut doc = RegistryDoc::new("viewer");
            doc.apply_state(1, true, 0, vec![original.clone()]);
            assert!(!doc.chat_parent_unknown("sparse"));
            for (seq, row, is_archived) in [(2, &archived, true), (3, &restored, false)] {
                match delivery {
                    0 => assert!(doc.apply_rows(seq, vec![row.clone()])),
                    1 => {
                        doc.apply_state(seq, false, 0, vec![row.clone()]);
                    }
                    _ => {
                        doc.apply_state(seq, true, 0, vec![row.clone()]);
                    }
                }
                doc = RegistryDoc::from_bytes(&doc.to_bytes().unwrap(), "viewer").unwrap();
                assert!(!doc.chat_parent_unknown("sparse"));
                assert_eq!(doc.chat("sparse").unwrap().unwrap().archived, is_archived);
                assert_eq!(doc.overlay_row(KIND_CHATS, "sparse").unwrap().clocks.get(CHAT_PARENT), Some(&seed.hlc));
            }
            let parent = legacy_chat_op("sparse", OpKind::Update, 4, fields([(CHAT_PARENT, json!("real-parent"))]));
            let row = apply_op(Some(&restored), &parent).0.unwrap();
            assert!(doc.apply_rows(4, vec![row]));
            assert!(!doc.chat_parent_unknown("sparse"));
            assert_eq!(doc.chat("sparse").unwrap().unwrap().parent_chat_id.as_deref(), Some("real-parent"));
        }

        let mut fresh = RegistryDoc::new("fresh");
        fresh.apply_state(2, true, 0, vec![archived]);
        assert!(fresh.chat_parent_unknown("sparse")); // indistinguishable from an old claim
    }

    #[test]
    fn already_archived_legacy_creates_and_claims_remain_distinct() {
        let snapshot = ["created", "old-claim", "marked-claim"].map(|id| {
            let mut set = fields([
                ("id", json!(id)), ("deviceId", json!("host")), ("createdAt", json!(1)),
            ]);
            if id == "created" {
                set.insert("roomGen".into(), json!(2));
                set.insert("archived".into(), json!(false));
            } else if id == "marked-claim" {
                set.insert(CHAT_PARENT_CLAIM.into(), json!(true));
            }
            let seed = legacy_chat_op(id, OpKind::Upsert, 2, set);
            let mut row = apply_op(None, &seed).0.unwrap();
            for (ms, key, value) in [
                (3, "roomGen", json!(2)), (4, "title", json!("Named")),
                (5, "archived", json!(true)),
            ] {
                if id != "created" || key != "roomGen" {
                    let update = legacy_chat_op(id, OpKind::Update, ms, fields([(key, value)]));
                    row = apply_op(Some(&row), &update).0.unwrap();
                }
            }
            assert!(!row.clocks.contains_key(CHAT_PARENT));
            row
        });
        let mut doc = RegistryDoc::new("viewer");
        doc.apply_state(1, true, 0, snapshot.clone().into());
        assert!(!doc.chat_parent_unknown("created"));
        assert!(doc.chat_parent_unknown("old-claim"));
        assert!(doc.chat_parent_unknown("marked-claim"));
        let seed = row_to_seed_op(&snapshot[0]);
        assert_eq!(seed.set.unwrap().get(CHAT_PARENT), Some(&Value::Null));
        assert_eq!(seed.clocks.unwrap().get(CHAT_PARENT), snapshot[0].clocks.get("id"));

        // Even a parent decision clocked before the claim can land: the claim
        // never wrote that field. The marker does not override the decision.
        let parent = legacy_chat_op("marked-claim", OpKind::Upsert, 1, fields([(CHAT_PARENT, json!("parent"))]));
        let row = apply_op(Some(&snapshot[2]), &parent).0.unwrap();
        assert!(doc.apply_rows(2, vec![row]));
        let mut doc = RegistryDoc::from_bytes(&doc.to_bytes().unwrap(), "viewer").unwrap();
        doc.claim_chat("marked-claim", None, None, Utc::now());
        assert_eq!(doc.pending_len(), 0);
        assert!(doc.chat_parent_unknown("old-claim"));
        assert!(!doc.chat_parent_unknown("marked-claim"));
        assert_eq!(doc.chat("marked-claim").unwrap().unwrap().parent_chat_id.as_deref(), Some("parent"));
    }
}
