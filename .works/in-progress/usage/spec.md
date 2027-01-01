# Usage — technical spec

Status: **designed, not started**. Written 2026-12-10; plan-limit rules
(§8.1–8.4), path safety and the test clock added 2027-01-01.
[← README](README.md) · [plan](plan.md) · [decisions](decisions.md)

Code references were checked on 2026-12-10 and re-checked on `master`
`a4cea49a6` (2027-01-01). Every conclusion in §2 still holds there, but line
numbers have drifted (for example `AgentEvent::Usage` is now at
`crates/proto/src/agent.rs:1174`, the doc-writer no-op at
`crates/doc/src/parts.rs:692`, the `ContextUsage` handler at
`crates/engine/src/sessions.rs:8663`, `remember_harness_session` at
`sessions.rs:4753`, `forwardable()` at `crates/engine/src/rpc.rs:2718`,
`AgentUsageWindow` at `crates/proto/src/entities.rs:1647`). Find code by
symbol name, not by line.

---

## 1. Goals and non-goals

### Goals

| # | Goal | Phase |
|---|---|---|
| G1 | **Token and cost history from local agent logs.** The first open shows every session still on disk, not just new turns. Reading the logs is the import. | P1 |
| G2 | **Correct numbers.** Each record is counted once, even when it shows up in several log lines, forks, resumed sessions or later rescans. Every dollar figure says where it came from: reported by the provider, priced from a rate table, or unpriced. | P1 |
| G3 | **History survives log cleanup.** Records already ingested stay after the source file is deleted (Claude prunes its logs after about 30 days). Retention is a setting. | P1 |
| G4 | **Plan limits, live.** Session, weekly and monthly windows per account, with pace ("ahead / on pace / under") and reset times. Updated during a turn, not only by the 5-minute probe. | P2 |
| G5 | **Attribution.** Usage is shown per Zeron project and chat, plus an "Outside Zeron" bucket. | P3 |
| G6 | **Explicit import and export.** A versioned file format; importing the same file twice changes nothing. "Import folder…" for a copied log directory from another machine. | P3 |
| G7 | **Multi-device.** One combined view across the user's devices, without counting the same log directory twice. | P3 |
| G8 | **Plugin access.** Plugins can read summaries and react to new usage. | P4 |
| G9 | **Mobile.** The same view on the phone. | P5 |

### Non-goals (for now)

- External quota hubs or HTTP quota sources, and redeeming reset credits.
- Windows ↔ WSL physical-file identity.
- Switching accounts or models automatically when quota runs out. That is a
  separate feature; it can consume this ledger later.
- Reconciling against provider invoices.
- Syncing the ledger through the cloud. Each device owns its ledger, and
  devices are combined at read time (§9).
- Reading conversation content. The ledger stores counts, model ids, session
  ids and timestamps only.

---

## 2. Current state (what exists today)

| Area | State | Reference |
|---|---|---|
| `AgentEvent::Usage` | Only `input_tokens` and `output_tokens`. Emitted by every harness, then **dropped**: the doc writer ignores it and nothing persists it. | `crates/proto/src/agent.rs:1035`, `crates/doc/src/parts.rs:668-674` |
| Harness parsing losses | Claude `UsageBody` keeps 2 fields (cache tokens and `total_cost_usd` are lost). Codex drops `cachedInputTokens` and the cumulative total. pi sums cache into input and ignores `usage.cost`. OpenCode ignores `info.cost`. | `crates/harness/src/claude/wire.rs:253`, `codex/normalize.rs:259-270`, `pi/normalize.rs:87-100`, `opencode/mod.rs:3387-3402` |
| Context occupancy | Fully wired: `meta.contextUsage` drives the composer ring. Not billing, and out of scope here. | `docs/context-usage.md` |
| Plan limits | HTTP probes per harness. Windows are `{label, used_fraction, resets_at}`, cached in `agent-accounts/usage-cache.json` and shown on the provider cards. | `crates/proto/src/plan_usage.rs`, `crates/engine/src/agent_accounts.rs`, `crates/engine/src/agent_accounts/usage.rs`, `apps/zgx/ui/ds/provider_card.luau` |
| Live limit signals | Claude `rate_limit_event` and Codex `account/rateLimits/updated` are used only to write error text. `PlanUsage` is a no-op except for Muse. | `claude/normalize.rs:1200-1210`, `codex/normalize.rs:206-217`, `crates/engine/src/registry.rs:146-153` |
| Chat → native session | The chat row stores `harnessSessionId`, `harnessSessionCwd` and `harnessSessionHarness`. Only the **latest** id is kept. | `crates/doc/src/workspace.rs:222`, `crates/engine/src/workspace_host.rs:784-818` |
| Run journal | `<store>/journals/<chat>.jsonl` holds every `AgentEvent`, including `Usage`, but lines carry **no timestamp**. | `crates/engine/src/run_journal.rs:22-27` |
| Plugin API | Usage-limit reads and events exist (`usage`, `usage_refresh`, `usage.changed/threshold/reset/limit.hit`). No token data and no history op. Plugin storage is deleted on uninstall. | `crates/engine/src/plugins/agents.rs:21-53, 505-620`, `crates/engine/src/plugins/mod.rs:52-68` |
| Mobile | No plugin runtime. | `crates/mobile/src` |
| Pricing | No desktop price table. The only one is the edge PR-review table. | `edge/src/pr-review-cost.ts` |

---

## 3. Architecture

```
 ~/.claude/projects/**   ~/.codex/sessions/**   ~/.pi/agent/sessions/**   (P3) OpenCode db, Grok
          │                       │                        │
          └────────── Readers (one per provider: roots + line format + resumable state) ──┐
                                                                                         │
 AgentEvent::Usage for harnesses with no native reader (P3, "zeron-live") ───────────────┤
 Import file / extra folder (P3) ─────────────────────────────────────────────────────────┤
                                                                                         ▼
                     crates/usage  ── <store_root>/usage.sqlite3
                       ├─ scanner     incremental, offset + guard hash, single-flight per source
                       ├─ store       source · file · record(dedupe_key PK) · session_link
                       ├─ pricing     rate table (fetched + seed + overrides), cost at query time
                       └─ query       15-min UTC slots → IANA-zone day/hour buckets
                                                                                         │
 crates/engine  UsageService: triggers, prefs, consent, session links, RPCs (forwardable)
                                                                                         │
 crates/proto   usage.rs (wire) · usage_view.rs (rollups, formatting, multi-device merge)
                                                                                         │
       apps/zgx  /usage page (Cost · Tokens · Limits)      crates/mobile (P5)     plugins (P4)
```

**Key decisions**

1. **The agents' logs are the source of truth.** Zeron's own live events are
   used only for things that are happening now (context, plan windows) and as
   a "rescan now" trigger. The exception is harnesses that write no usable
   logs (§5.6). One pipeline means no second set of numbers that disagrees.
2. **SQLite ledger with a content-derived primary key.** Dedupe is an
   `ON CONFLICT` upsert with a per-record merge policy. Rescans and imports
   are idempotent by construction.
3. **Tokens are stored; cost is computed at query time.** Price updates and
   user overrides apply to history retroactively. Money is integer micro-USD.
4. **A new crate, `crates/usage`,** pure apart from rusqlite, testable with
   fixture files. The engine only wires it up.
5. **Per-device ledgers, merged at read time** by source fingerprint.
6. **The desktop page is built in** (not a plugin) because mobile has no
   plugin runtime and needs the same view. Plugins get read access in P4.

---

## 4. Data model

### 4.1 Token invariants

```rust
pub struct UsageTokens {
    pub uncached_input: u64,  // input not served from cache
    pub cache_read: u64,      // input served from cache
    pub cache_write_5m: u64,  // input written to cache, 5-minute tier (or unknown tier)
    pub cache_write_1h: u64,  // input written to cache, 1-hour tier
    pub output: u64,          // includes reasoning
    pub reasoning: u64,       // subset of output, never add it to output again
}
// input_total = uncached_input + cache_read + cache_write_5m + cache_write_1h
// total       = input_total + output
```

Readers must normalise to these **disjoint** input channels. For example,
Codex's `input_tokens` includes cached tokens, so the reader subtracts them.
Negative or overflowing values make the line malformed: it is counted in
`malformed_records` and skipped.

### 4.2 Internal record (`crates/usage`)

```rust
pub struct UsageRecord {
    pub provider: HarnessId,           // claude-code, codex, pi, opencode, grok, …
    pub ts_ms: i64,                    // event time from the log (UTC ms)
    pub model: String,                 // as recorded, e.g. "claude-fable-5-2", "openai/gpt-6.1"
    pub rate_model: Option<String>,    // name to price under, if different (provider prefix stripped, …)
    pub session_id: Option<String>,    // native harness session id
    pub tokens: UsageTokens,
    pub reported_cost_micros: Option<u64>,
    pub speed: Speed,                  // Standard | Fast | Ultrafast
    pub key: DedupeKey,
}

pub enum DedupeKey {
    /// Stable across files (message id, response id, …), with how copies combine.
    Natural { key: String, merge: Merge },
    /// No natural id: derived from (file, byte offset). Valid only while the file
    /// is not rewritten (see §6.3).
    Offset,
}

pub enum Merge {
    Max,   // partial copies of a growing record: keep the per-channel maximum (Claude stream frames)
    Min,   // the record is written once complete; a larger copy is stale (Grok)
    Exact, // copies are identical; ignore later ones
}
```

### 4.3 SQLite schema — `<store_root>/usage.sqlite3`

There is one file per profile, separate from `docs.sqlite3`. The ledger is
device-local and must never ride doc sync. WAL mode; schema version in `meta`.

```sql
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- keys: schema_version, host_id (random UUID minted on first open, stable per profile)

CREATE TABLE source (
  id            INTEGER PRIMARY KEY,
  fingerprint   TEXT NOT NULL UNIQUE,  -- hex sha256(host_id \0 provider \0 realpath(root) \0 volume_id)
  provider      TEXT NOT NULL,
  kind          TEXT NOT NULL,         -- 'native' | 'live' | 'import' | 'folder'
  root          TEXT,                  -- absolute dir (native/folder); null for live/import
  volume_id     TEXT,                  -- "dev:inode" of root (unix); null elsewhere
  label         TEXT,                  -- shown in source notices
  status        TEXT NOT NULL DEFAULT 'ok', -- ok | partial | failed | missing
  message       TEXT,
  scanned_at_ms INTEGER
);

CREATE TABLE file (
  id             INTEGER PRIMARY KEY,
  source_id      INTEGER NOT NULL REFERENCES source(id),
  path           TEXT NOT NULL UNIQUE,
  size           INTEGER NOT NULL,
  mtime_ms       INTEGER NOT NULL,
  resume_offset  INTEGER NOT NULL DEFAULT 0, -- end of last complete line ingested
  guard_hash     INTEGER,                    -- FNV-1a 64 of the 64 bytes before resume_offset
  parser_state   BLOB,                       -- reader-specific, serde (postcard/JSON)
  malformed      INTEGER NOT NULL DEFAULT 0,
  present        INTEGER NOT NULL DEFAULT 1, -- 0 once the file is gone; its records stay
  last_scan_ms   INTEGER
);

CREATE TABLE record (
  dedupe_key           TEXT PRIMARY KEY,  -- "claude:<msgid>:<reqid>", "o:<file_id>:<offset>", …
  source_id            INTEGER NOT NULL REFERENCES source(id),
  file_id              INTEGER,           -- first file it was seen in
  provider             TEXT NOT NULL,
  ts_ms                INTEGER NOT NULL,
  model                TEXT NOT NULL,
  rate_model           TEXT,
  session_id           TEXT,
  uncached_input       INTEGER NOT NULL,
  cache_read           INTEGER NOT NULL,
  cache_write_5m       INTEGER NOT NULL,
  cache_write_1h       INTEGER NOT NULL,
  output               INTEGER NOT NULL,
  reasoning            INTEGER NOT NULL,
  reported_cost_micros INTEGER,
  speed                TEXT NOT NULL DEFAULT 'standard',
  merge                TEXT NOT NULL      -- max | min | exact | offset
);
CREATE INDEX record_ts      ON record(ts_ms);
CREATE INDEX record_session ON record(provider, session_id);
CREATE INDEX record_file    ON record(file_id);

CREATE TABLE session_link (
  provider      TEXT NOT NULL,
  session_id    TEXT NOT NULL,
  chat_id       TEXT NOT NULL,
  first_seen_ms INTEGER NOT NULL,
  PRIMARY KEY (provider, session_id)
);
```

**Upsert semantics:**

- `INSERT … ON CONFLICT(dedupe_key) DO UPDATE` with a merge expression that
  depends on the stored `merge`: `max(col, excluded.col)` per channel for
  `max`, `min` for `min`, no-op for `exact`.
- The first copy keeps its `ts_ms`, `model`, `session_id` and `file_id`, so a
  record never moves between buckets.
- `reported_cost_micros` merges like the token channels.

Project is **not** stored. It is resolved at query time from the chat's
`spaceId` in the registry, so moving a chat between projects moves its usage.

### 4.4 Wire types (`crates/proto/src/usage.rs`)

```rust
pub const USAGE_CONTRACT_VERSION: u32 = 1;
pub const USAGE_MERGE_COMPATIBLE_SINCE: u32 = 1;

pub struct UsageSummaryParams {
    pub since_day: String,              // "YYYY-MM-DD" in time_zone
    pub until_day: String,              // inclusive
    pub time_zone: String,              // IANA name; fixed offsets rejected (DST)
    pub resolution: UsageResolution,    // Day | Hour
    pub since_ms: Option<i64>,          // hour mode: exact window
    pub until_ms: Option<i64>,
    pub group: UsageGroup,              // None | Project | Chat   (P3)
    pub model_filter: Option<Vec<String>>,
    pub provisional: bool,              // answer from the ledger now, don't wait for a scan
    pub await_refresh: bool,            // run/await a scan first
    pub target_device_id: Option<String>,
}

pub struct UsageSummary {
    pub contract_version: u32,
    pub read_at_ms: i64,
    pub host_id: String,
    pub time_zone: String,
    pub since_day: String,
    pub until_day: String,
    pub buckets: Vec<UsageBucket>,
    pub sources: Vec<UsageSourceInfo>,
    pub pricing: UsagePricingInfo,
    pub access_requests: Vec<UsageAccessRequest>,
    pub coverage_since_ms: Option<i64>, // oldest ts the ledger can vouch for (retention-clamped)
    pub refreshing: bool,
}

pub struct UsageBucket {
    pub day: String,                    // local day
    pub hour_start_ms: Option<i64>,     // hour mode
    pub provider: String,
    pub model: String,
    pub source: String,                 // source fingerprint (for multi-device merge)
    pub project_id: Option<String>,     // group = Project | Chat
    pub chat_id: Option<String>,        // group = Chat
    pub tokens: UsageTokens,
    pub cost_micros: u64,
    pub category_cost_micros: CategoryCost, // input, cache_read, cache_write, output
    pub cache_savings_micros: u64,
    pub fast_cost_micros: u64,
    pub records: u64,
    pub reported_records: u64,
    pub priced_records: u64,
    pub unpriced_records: u64,
    pub unpriced_tokens: u64,
    pub sessions: u64,                  // distinct sessions in this cell (do not sum across cells)
}

pub struct UsageSourceInfo {
    pub fingerprint: String,
    pub provider: String,
    pub kind: String,
    pub label: String,
    pub status: String,                 // ok | partial | failed | missing
    pub message: Option<String>,
    pub scanned_files: u64,
    pub skipped_files: u64,
    pub malformed_records: u64,
    pub distinct_sessions: u64,         // the number to total, not bucket.sessions
    pub refreshing: bool,
}

pub struct UsagePricingInfo { pub status: String /* fresh|cached|seed|unavailable */,
                              pub source: String, pub fetched_at_ms: Option<i64>, pub known_models: u32 }

pub struct UsageAccessRequest { pub provider: String, pub paths: Vec<String> }
```

All structs use `#[serde(rename_all = "camelCase")]`, with defaulted optional
fields so older peers can still read newer replies. A client refuses to merge
a summary whose `contract_version` falls outside
`[USAGE_MERGE_COMPATIBLE_SINCE, USAGE_CONTRACT_VERSION]` and says why
("device X needs an update"), instead of misreading it.

---

## 5. Readers

```rust
pub trait UsageFormat: Send + Sync {
    type State: Default + Serialize + DeserializeOwned;
    /// ASCII needles; a line containing none is skipped before JSON parsing (memchr).
    fn markers(&self) -> &'static [&'static [u8]];
    fn parse_line(&self, line: &[u8], state: &mut Self::State, out: &mut Vec<UsageRecord>) -> LineResult;
}
pub enum LineResult { Ok, Ignored, Malformed }

pub trait UsageReader: Send + Sync {
    fn provider(&self) -> HarnessId;
    /// Directories to walk, given the device's homes and the person's extra folders.
    fn roots(&self, ctx: &RootCtx) -> Vec<Root>;          // Root { dir, file_filter: FileFilter }
    fn format(&self) -> &dyn DynFormat;                    // object-safe wrapper over UsageFormat
    fn rate_model(&self, model: &str) -> Option<String> { None }
}
```

Parsers deserialize into minimal borrowed structs (`#[serde(borrow)]`),
never into `serde_json::Value`. Unknown fields are ignored and unknown line
types return `Ignored`. Format drift therefore degrades to "fewer records"
plus a malformed counter, never to a scan failure.

### 5.1 Claude Code (P1)

- **Roots:** for each Claude config dir known to the device (`CLAUDE_CONFIG_DIR`,
  `~/.claude`, plus any account homes Zeron manages,
  `crates/engine/src/agent_accounts.rs:130`), walk `<root>/projects/**/*.jsonl`.
  This includes `<session>/subagents/agent-*.jsonl`, which is real spend and
  carries the parent's `sessionId`.
- **Markers:** `"usage"` and `"assistant"`.
- **Line selection:** `type == "assistant"`, `message.usage` present, `timestamp`
  parses, and `message.model` non-empty and not `<synthetic>`.
- **Mapping:**
  - `input_tokens` → `uncached_input`
  - `cache_read_input_tokens` → `cache_read`
  - `cache_creation.ephemeral_1h_input_tokens` → `cache_write_1h`
  - `cache_creation_input_tokens − 1h` → `cache_write_5m`
  - `output_tokens` → `output`
  - `reasoning` = 0 (thinking is folded into output)
  - top-level `costUSD` → `reported_cost_micros`
  - `usage.speed == "fast"` → `Fast`
- **Advisor calls:** each `message.usage.iterations[]` entry of type
  `advisor_message` with its own model becomes an extra record keyed
  `…:advisor:<i>`.
- **Key:** `claude:<message.id>:<requestId>`, `Merge::Max`. The same assistant
  message appears once per content block, and also in forked or resumed
  files. Fall back to `Offset` only when both ids are missing.
- **Session:** `sessionId`.
- **Repeats are normal.** The CLI writes the same assistant message more than
  once (per content block, and again in replayed or forked files). Sidechain
  (`isSidechain`) traffic lives in the subagent files and **is** counted as
  spend, attributed to the parent session. `Merge::Max` on the natural key is
  what keeps this correct; fixtures must include both cases.
- **Path safety.** Every root, and every file found under it, is canonicalized
  (symlinks resolved) and checked to stay inside its root before it is opened.
  A saved or imported path can never make the scanner read an arbitrary file.

### 5.2 Codex (P1)

- **Roots:** `<CODEX_HOME or ~/.codex>/sessions/**/rollout-*.jsonl`, and
  `archived_sessions/` if present.
- **State:** `{ session_id, model, service_tier, fork_anchor_ms, last_total: Option<UsageTokens> }`.
- **Lines:**
  - `session_meta` sets `session_id`. If `forked_from_id` or
    `source.subagent.thread_spawn.parent_thread_id` is present, it also sets
    `fork_anchor_ms`.
  - `turn_context` sets `model`.
  - Thread-settings lines set `service_tier` (→ speed).
  - `event_msg` with `payload.type == "token_count"` produces the records.
- **Delta rule:**
  - Prefer `info.last_token_usage`.
  - Check it against `total_token_usage` versus `last_total`. If the total is
    unchanged, it is a duplicate emission: skip. If the total went down, the
    counter was reset (restart or replay): take `last_token_usage` and set a
    new baseline.
  - Never sum cumulative totals.
- **Mapping:**
  - `input_tokens − cached_input_tokens − cache_write` → `uncached_input`
  - `cached_input_tokens` → `cache_read`
  - `output_tokens` → `output`
  - `reasoning_output_tokens` → `reasoning`
- **Fork copy:** records within 1 s of `fork_anchor_ms` belong to the copied
  parent history. Skip them.
- **Key:** if the line carries a per-request id (response id), use
  `codex:<session>:<response_id>` with `Exact`. Otherwise use `Offset`.
- **Bonus (P2):** `rate_limits` on `token_count` can seed limit windows when
  the probe has never succeeded.

### 5.3 pi (P1)

- **Roots:** `$PI_CODING_AGENT_SESSION_DIR`, else `$PI_CODING_AGENT_DIR/sessions`,
  else `~/.pi/agent/sessions`, plus any configured `sessionDir`
  (`crates/harness/src/pi/sessions.rs:126-180`).
- **Lines:** the `session` header (sets `session_id`), and `message` entries
  with an assistant role and `usage {input, output, cacheRead, cacheWrite, cost{total}}`.
- **Mapping:** pi's input and cache counters are already disjoint.
  `cacheWrite` → `cache_write_5m`. `cost.total > 0` → reported.
- **Model:** `<provider>/<model>`; `rate_model` strips the provider prefix.
- **Key:** `pi:<entry.id>:<timestamp>:<model>` with `Exact`. Entry ids are
  short, so the timestamp and model are needed for uniqueness. There is no
  session in the key, so copies in forked files dedupe.

### 5.4 OpenCode (P3)

- Open `opencode*.db` read-only (`SQLITE_OPEN_READ_ONLY`, `immutable=1` is
  **not** safe while OpenCode is running, so use a normal read-only
  connection with `busy_timeout`). Search `$OPENCODE_DATA_DIR`, then
  `$XDG_DATA_HOME/opencode`, then `~/.local/share/opencode`.
- Rows of type `assistant` / `compaction`. Fields: `tokens.{input,output,reasoning,cache.read,cache.write}`,
  `cost`, `model`, `time.created`.
- `cost == 0` is reported only for `-free` models. Otherwise it means unknown,
  and the record is priced from the table.
- **Key:** `opencode:<messageId>`, `Exact`.
- Not a line format: implemented as a `scan` reader (custom walker
  returning records), and incremental by `time.created` watermark in
  `parser_state`.

### 5.5 Grok (P3)

- Only `~/.grok/sessions/**/updates.jsonl` (other files there are huge).
  Lines with `params.update.sessionUpdate == "turn_completed"`.
- `usage.modelUsage{model → tokens}` expands to one record per model.
- `costUsdTicks / 1e10` USD. Unticked residual cost is split by token share.
- **Key:** `grok:<session>:<prompt_id>:<ts>:<model>` with `Min`, because
  prompt ids restart per process.

### 5.6 zeron-live (P3): harnesses with no usable native log

Cursor, Devin, Hermes, Fx, Antigravity and Muse write no logs Zeron can read.
For these harnesses only (a static allow-list, so a harness with a native
reader can never be counted twice):

- The engine handles `AgentEvent::Usage` where it already handles
  `ContextUsage` (`crates/engine/src/sessions.rs:7325`) and writes the record
  directly.
- **Key:** `zeron:<chat_id>:<journal_seq>`, `Exact`. `ts_ms` = now. Model =
  the run's current model. Session = the harness session id. The chat link is
  known directly.
- This requires the extended event (§7.1). Old journals have no timestamps,
  so there is **no** journal backfill.

### 5.7 Extra folders and imports (P3)

"Import folder…" adds a `source(kind='folder', root=…)` with a chosen
provider. The same reader runs on it. Import files are covered in §10.

---

## 6. Scanner

### 6.1 Triggers

| Trigger | Scope | Notes |
|---|---|---|
| Engine start | all allowed sources | Deferred **30 s after boot**, idle priority, so warm start and the memory budgets in `docs/memory-plan.md` are untouched. |
| `turn.finished` | the provider of that chat | Debounced 5 s per provider. Picks up the turn just written. |
| `GetUsageSummary{await_refresh}` | all | Single-flight. Concurrent callers share one scan. |
| Hourly timer | all | Only while the app has a window open. |
| Settings change (access granted, folder added, retention) | affected sources | |

### 6.2 Per-file algorithm

```
stat(path)
if no row:                       parse from 0
elif size == row.size && mtime == row.mtime:   skip
elif size > row.size && fnv64(bytes[off-64..off]) == row.guard_hash:
                                 restore parser_state; parse from resume_offset
else (shrunk / rewritten):       DELETE FROM record WHERE file_id = ? AND merge = 'offset';
                                 reset state; parse from 0
commit only complete lines; an unterminated last line is left for next time
update file row (size, mtime, resume_offset, guard_hash, parser_state, malformed) in the same transaction
```

- **Walk:** `walkdir`, no symlink following, per-reader file filter. Files
  whose `mtime` is older than the retention cutoff are skipped without opening.
- **I/O:** 256 KiB `BufReader`, line split with `memchr`, marker prefilter
  before serde. Records are batch-inserted 1,000 per transaction.
- **Missing files:** set `present = 0`. Their records are kept (G3).
- **Concurrency:** a dedicated thread pool (≤ 4 threads, low priority), one
  writer connection, single-flight per source. Scans never block the engine
  runtime (`spawn_blocking`).

### 6.3 Retention

- `retention_days` defaults to **92**; `0` means unlimited.
- After each scan:
  - `DELETE FROM record WHERE ts_ms < cutoff`
  - delete `file` rows with `present = 0` and no records
  - `coverage_since_ms = max(cutoff, oldest ts)`
- The UI never claims coverage before `coverage_since_ms`.

### 6.4 Budgets (release build, Apple M-series)

| Measure | Budget |
|---|---|
| First scan, 1.5 GB / 1,500 files | ≤ 60 s, scanner RSS ≤ +40 MB |
| Rescan, nothing changed | ≤ 300 ms |
| Rescan after one turn | ≤ 100 ms |
| `GetUsageSummary` 90 days, 1 M records, day resolution | ≤ 150 ms |
| Engine idle RSS with usage enabled | +≤ 5 MB |

A synthetic log generator (`scripts/usage-synth.rs` or a `crates/usage` bench)
backs these numbers.

---

## 7. Harness changes

### 7.1 Extend `AgentEvent::Usage` (P3, additive)

```rust
Usage {
    input_tokens: u64,              // unchanged meaning: uncached input (see below)
    output_tokens: u64,
    #[serde(default)] cache_read_tokens: u64,
    #[serde(default)] cache_write_tokens: u64,
    #[serde(default)] reasoning_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] cost_usd: Option<f64>,
}
```

Old peers ignore the new fields; new peers default them. Per-harness fixes
come as separate small tasks:

| Harness | Change |
|---|---|
| Claude | Extend `UsageBody` with cache read/creation. Parse `total_cost_usd` and type `modelUsage`. |
| Codex | Read `last.cachedInputTokens` and `reasoningOutputTokens`. Attach the model from the turn. |
| pi | Stop summing cache into input. Pass `usage.cost.total`. |
| OpenCode | Pass `info.cost`, the cache counts and the model id. |
| ACP / Cursor / Muse | Pass whatever the wire carries (usually input/output only). |

Today's consumers of `Usage` must be checked for the input-semantics change
(Claude currently reports only uncached input; pi reports input + cache).

### 7.2 Live plan windows (P2)

| Source | Today | Change |
|---|---|---|
| Claude `rate_limit_event` | error text only | Extend `RateLimitInfo` with `resetsAt`, `utilization`, `rateLimitType`. Emit `PlanUsage` with the affected window (partial update). |
| Codex `account/rateLimits/updated` | error text only | Map primary/secondary to windows by `windowDurationMins`. Emit `PlanUsage`. |
| `registry.record_plan_usage` | no-op except Muse | Merge into the accounts usage cache for every harness (§8). |

---

## 8. Plan limits (P2)

### 8.1 Window model (additive)

```rust
pub struct AgentUsageWindow {
    pub label: String,
    pub used_fraction: f32,
    pub resets_at: Option<DateTime<Utc>>,
    #[serde(default)] pub id: Option<String>,             // stable per provider: "five_hour", "seven_day", "seven_day_opus", "primary", …
    #[serde(default)] pub kind: Option<UsageWindowKind>,  // Session | Weekly | Monthly | Other
    #[serde(default)] pub window_minutes: Option<u32>,    // 300, 10080, …
}
```

Populate these fields in every parser in `crates/proto/src/plan_usage.rs` and
`crates/engine/src/agent_accounts/usage.rs`:

- **Claude:** `five_hour` → Session/300; `seven_day` → Weekly/10080.
  Model-scoped weekly windows come from both the legacy keys
  (`seven_day_sonnet`, `seven_day_opus`) and the general
  `rate_limits.model_scoped[] {display_name, utilization, resets_at}` list,
  with ids `seven_day_<slug(display_name)>` and label `Weekly · <display_name>`.
- **Codex:** primary/secondary windows from `limit_window_seconds`.
- A source that reports a bucket as disabled or absent produces **no window**.
  A missing meter is better than a false 100%.

Extra usage (credits) is account-level, not a window:

```rust
pub struct AgentExtraUsage {          // on AgentAccount, additive
    pub enabled: bool,
    pub used_fraction: Option<f32>,   // utilization when the provider reports one
    pub used_credits: Option<f64>,
    pub monthly_limit: Option<f64>,
}
```

Claude reports it as `extra_usage{is_enabled, used_credits, monthly_limit, utilization}`.
The Limits tab shows it as an "Extra usage: available / used up" row (§13.1).

**Unit normalization.** Every parser converts to `used_fraction ∈ [0,1]` and
`resets_at: DateTime<Utc>`. Each row below gets a unit test:

| Source | Used | Reset |
|---|---|---|
| Claude `oauth/usage` / CLI `get_usage` | `utilization` 0..100 | RFC3339 |
| Claude stream `rate_limit_event` | `utilization` **0..1** (negative = unknown → skip) | unix **seconds** (treat values ≥ 1e12 as ms) |
| Codex `wham/usage` | `used_percent` 0..100 | `reset_at` unix seconds |
| Codex app-server `account/rateLimits/updated` | `usedPercent` 0..100 | `resetsAt` unix seconds |
| Antigravity | `remaining_fraction` → `1 − remaining` | epoch/0 = no reset |

Clamp to `[0,1]` after conversion. A value outside `[0,100]` before scaling
makes the window malformed, and it is dropped.

### 8.2 Merge rules

- A partial update (a stream event) merges **by `id`**. Windows it omits stay
  as they are.
- A probe failure keeps the last good windows and sets `usage_error`; the UI
  shows them as stale (§13.1), never as blank or 0%.
- An update older than the stored `checked_at` is discarded.
- A window from an `unsupported` state is never resurrected.
- **A window whose `resets_at` has passed is dropped**, not shown at its old
  percentage. It reappears with the next report. Every consumer (levels, pace,
  "limited", any future auto-switch) ignores expired windows.
- **Probe vs stream race:**
  - Record the windows before a probe starts.
  - If a stream update changed a window while the probe was in flight, that
    window keeps the stream value.
  - If the probe fails but a stream already refreshed a window meanwhile,
    nothing is marked stale.
- **Updates are bound to the login that produced them.** A probe or stream
  result carries the account key and the credential fingerprint it was made
  with. If the account was signed out or re-created, or its credential or
  organization changed before the result lands, the result is dropped. A
  stream started under one login never writes usage into another.

### 8.3 Pace (pure, `crates/proto/src/usage_view.rs`)

```
elapsed  = 1 − (resets_at − now) / window_minutes
expected = elapsed            // fraction of the window used if spending evenly
delta    = used_fraction − expected
status   = Ahead (delta > +0.05) | OnTrack (|delta| ≤ 0.05) | Under (delta < −0.05)
runs_out = now + (1 − used) / (used / elapsed_time)   // only when Ahead; "Lasts until reset" otherwise
level    = Normal | Warn (≥ 0.80) | Critical (≥ 0.95) | Limit (≥ 1.0)
```

Windows without `window_minutes` show no pace.

**One threshold table** (`usage_view.rs`) serves every surface: desktop
page, provider cards, rail ring, mobile and plugin events (`usage.threshold`).
No surface hardcodes its own colours or cut-offs. Any future auto-switch
reads "near limit" from the same table.

### 8.4 Probe scheduling

The existing HTTP probes stay the primary path. What this section adds is the
policy around them:

| Rule | Value |
|---|---|
| Steady cadence per account | 5 min, only while a Zeron window is visible (or a plugin service asked) |
| Manual refresh floor | 60 s |
| Failure backoff | `min(1 h, max(5 min, 2 × previous))`; `Retry-After` wins if longer |
| Cancelled by the caller | not a failure; no backoff |
| Concurrency | one probe in flight per account; a queued caller waits ≤ 10 s **outside** the probe's own 10 s deadline, then shares the result |
| After a turn | one probe 5 s after `turn.finished` if the last reading is older than 60 s |
| Slow reads | a read that outlives its caller still lands in the cache and serves the next caller |

**Optional Claude CLI probe (T2.7).** When the HTTP probe cannot be used for
a login (no refreshable token, 401 after refresh, a login Zeron must not
refresh itself), ask the CLI:

```
claude -p --input-format stream-json --output-format stream-json --verbose
       --no-session-persistence --strict-mcp-config --setting-sources ""
       --settings '{"disableAllHooks":true}'
stdin: {"type":"control_request","request_id":"init","request":{"subtype":"initialize"}}
       {"type":"control_request","request_id":"usage","request":{"subtype":"get_usage","skip_behaviors":true}}
```

- It sends no prompt and spends no tokens.
- The environment is rebuilt for that account: strip inherited
  `CLAUDE_CONFIG_DIR`, `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` and
  `CLAUDE_CODE_OAUTH_TOKEN`, then set the account's own.
- The reply uses the same fields as `oauth/usage` (`rate_limits.*`,
  `extra_usage`).
- A CLI probe runs only after a version and capability check cached by binary
  path + mtime. A CLI that doesn't answer `get_usage` is latched
  "unsupported" and never asked again until the binary changes. Some CLIs
  treat an unknown request as a prompt and spend a turn on it.

---

## 9. Attribution and multi-device

### 9.1 Session links

`session_link(provider, session_id) → chat_id` collects **every** native
session id a chat has ever had. The chat row keeps only the latest one, and
resume or fork can change it. It is filled from three places:

1. **Live:** wherever the engine calls `remember_harness_session`
   (`crates/engine/src/sessions.rs:7823-7841`, crash path `:2433`), also call
   `usage.link(provider, session_id, chat_id)`.
2. **Backfill (once, on first enable):**
   - every registry chat's `harness_session_id`;
   - `SessionStarted` / `Done` session ids found in each chat's run journal
     (`<store>/journals/<chat>.jsonl`);
   - pi's `zeron-sessions/*.json` map.
3. **Import:** links carried in an import file (§10).

Records with no link fall into **Outside Zeron**. Claude subagent files carry
the parent session id, so they are attributed to the parent chat.

### 9.2 Querying by project or chat

The engine runs:

```sql
SELECT … FROM record r LEFT JOIN session_link l USING (provider, session_id)
```

and then maps `chat_id` → `spaceId` from the registry in memory. Deleted
chats keep their `chat_id`; the UI labels them "Deleted chat".

### 9.3 Multi-device merge (client side, `usage_view.rs`)

1. The client calls `GetUsageSummary` on each online device in parallel. The
   method is forwardable: add it to `forwardable()` in
   `crates/engine/src/rpc.rs:2507`.
2. Group sources by `fingerprint` (union-find, so the same root seen from two
   devices, e.g. a cloud mount, collapses into one source).
3. One **owner** per source, ranked by status `ok > partial > failed`, then
   newest `read_at_ms`, then device id. Buckets from non-owners are dropped,
   except cells (`day|hour|provider|model`) the owner lacks when the owner is
   `partial`.
4. Totals, provider shares, model and day rollups, and cost quality
   (reported / priced / unpriced share) are computed after the merge.
   Sessions are summed per source using `distinct_sessions`, never from
   bucket sums.
5. Offline devices are listed as "not included".

---

## 10. Import and export (P3)

### 10.1 File format — `*.zeron-usage.jsonl` (optionally `.gz`)

```jsonl
{"type":"header","format":"zeron-usage","version":1,"exportedAtMs":1765324800000,"hostId":"…","since":"2026-09-01","until":"2026-12-10"}
{"type":"source","fingerprint":"ab12…","provider":"claude-code","kind":"native","label":"~/.claude"}
{"type":"link","provider":"claude-code","sessionId":"…","chatId":"…"}
{"type":"record","key":"claude:msg_…:req_…","source":"ab12…","provider":"claude-code","tsMs":…,"model":"…","rateModel":null,"sessionId":"…","tokens":{"uncachedInput":…,"cacheRead":…,"cacheWrite5m":…,"cacheWrite1h":…,"output":…,"reasoning":…},"reportedCostMicros":null,"speed":"standard","merge":"max"}
```

- **No computed cost** in the file. Prices are applied by whoever reads it.
- **No content:** only counts, model ids, session ids and chat ids.
- `Offset` keys are rewritten on export to `o:<source_fingerprint>:<path_hash>:<offset>`
  so they stay unique on the importing device.

### 10.2 Semantics

- **Export:** `ExportUsage{ since_ms?, until_ms?, path }`. The engine writes
  the file on its own device. The desktop gets the path from a save dialog.
- **Import:** `ImportUsage{ path }`.
  1. Validate the header (unknown major version → refuse with a message).
  2. Upsert sources as `kind='import'`, keeping the original fingerprint.
  3. Upsert links (no-op if they exist).
  4. Upsert records with their merge policy.
  5. Return `{ inserted, merged, unchanged, malformed }`.
- Importing the same file twice gives `inserted = 0`.
- Importing a file exported from a device whose logs this device also reads
  merges by natural key and does not double count.
- An import file carries **no filesystem paths** that are ever opened. Source
  `root` values in it are labels only. The file to import, and any folder
  added with "Import folder…", is canonicalized and checked like a native
  root (§5.1).
- **Import folder:** `AddUsageFolder{ provider, path }` / `RemoveUsageFolder{ fingerprint }`.
  Removing a folder source asks whether to keep or delete its records.

---

## 11. Pricing

- **Source:** the LiteLLM `model_prices_and_context_window.json` (raw GitHub
  URL, with the GitHub contents API as fallback), 10 s timeout.
- **Cache:** `<data_dir>/usage-prices.json`, TTL 24 h, refresh floor 60 s.
- **Seed:** a trimmed table compiled in (`include_str!`), regenerated by
  `scripts/usage-prices-seed.sh`, so an offline first run is not $0.
- **Status:** `fresh | cached | seed | unavailable`.
- **Unknown model:** a scan that meets a priceable model missing from the
  table forces one refetch per model per table, rate-limited.
- **Network toggle:** pref `usage.download_prices` (default on). When off,
  only the seed and overrides are used.
- **Parse:**
  - `input_cost_per_token`, `output_cost_per_token`,
    `cache_read_input_token_cost` (falls back to input),
    `cache_creation_input_token_cost` (falls back to input),
    `cache_creation_input_token_cost_above_1hr` (falls back to 5m write × 1.6).
  - Entries missing input or output prices are dropped.
  - `input_cost_per_token_above_<N>k_tokens` tiers apply **per request** when
    the prompt (input_total) exceeds N; multi-call records use the average.
  - Fast/priority rates or the `fast` multiplier apply when `speed != Standard`.
- **Model lookup:**
  1. user alias
  2. exact match
  3. strip a `[1m]`-style suffix
  4. `provider/name` → `name`
  5. harness maker prefix (`claude-code` → `anthropic/`, `codex` → `openai/`, …)
  6. unpriced

  Never price bare family names (`opus`, `sonnet`, `haiku`, `fable`) or
  `<synthetic>`.
- **Record cost:**
  - A user override beats everything.
  - If the provider reported a cost, it wins: category costs are scaled so
    they sum to the reported figure.
  - Otherwise the cost is priced per category.
  - Otherwise the record is unpriced (cost 0, counted in
    `unpriced_records` / `unpriced_tokens`).
- **Cache savings** = `cache_read × (input_rate − cache_read_rate)`.
- **Overrides:** `usage.price_overrides[model] = {input, output, cache_read, cache_write, cache_write_1h}`
  in USD per million tokens, plus `usage.model_aliases[from] = to`.

---

## 12. Settings, consent and RPCs

### 12.1 Prefs (registry prefs, persisted like `titles`, `crates/engine/src/registry.rs:580-596`)

```rust
pub struct UsageSettings {
    pub enabled: bool,                                   // default true once P1 ships
    pub retention_days: u32,                             // default 92; 0 = unlimited
    pub access: BTreeMap<String, UsageAccess>,           // provider → Unset | Allowed | Denied
    pub download_prices: bool,                           // default true
    pub price_overrides: BTreeMap<String, PriceOverride>,
    pub model_aliases: BTreeMap<String, String>,
}
```

**Consent.** A native source is read only when `access[provider] == Allowed`.
While it is `Unset`, `GetUsageSummary` returns an `access_requests` entry
listing the exact directories. The UI asks once per provider ("Zeron will
read token counts from ~/.claude/projects — never message content").
`zeron-live` and imports need no consent.

### 12.2 RPC methods (`crates/rpc/src/lib.rs` `methods`)

| Method | Params → Reply | Forwardable |
|---|---|---|
| `GetUsageSummary` | `UsageSummaryParams` → `UsageSummary` | yes |
| `RefreshUsagePrices` | `{}` → `UsagePricingInfo` | yes |
| `GetUsageSettings` | `{}` → `UsageSettings` | yes |
| `SetUsageSettings` | `UsageSettings` → `{}` | **no**: consent and folders are per device and are changed only from that device's own UI, so a phone can never grant filesystem access on a Mac |
| `ExportUsage` | `{since_ms?, until_ms?, path}` → `{records, path}` | no (local file) |
| `ImportUsage` | `{path}` → `{inserted, merged, unchanged, malformed}` | no |
| `AddUsageFolder` / `RemoveUsageFolder` | see §10.2 | yes |
| `ResetUsageLedger` | `{}` → `{}` (danger zone; deletes `usage.sqlite3`, rescans) | yes |

The **loading protocol** (client):

1. First call with `provisional: true`, which answers instantly from the
   ledger.
2. If the reply has `refreshing: true`, call again with
   `await_refresh: true`, keeping the provisional numbers on screen
   (dimmed "Updating Claude Code…").
3. A scan that reused only cached files still returns a final, non-stale
   answer.

---

## 13. UI

### 13.1 Desktop — route `/usage`

- **Placement:** a new route in `apps/zgx/ui/screens/shell/route.luau`
  (`usage = "/usage"`), a sidebar entry, shortcut `mod+U`, and the command
  palette. The screen lives in `apps/zgx/ui/screens/usage/`. The bridge
  (reply → Luau tables via the `usage_view` rollups) lives in
  `apps/zgx/src/usage.rs`.
- **Header:** tabs **Cost · Tokens · Limits** (`C`/`T`/`L`); windows **24h · 7d · 30d · 90d**,
  where 24h uses hour resolution. The last choice persists (`ui.persist`).
  Device filter (all / one), provider filter, group-by.
- **Cost / Tokens tab:**
  - Headline `$123.45` or `45.6M tokens` · `N sessions`. "API estimate" with
    an info popover when any records were model-priced or unpriced ("excludes
    3% of tokens on models with no known price").
  - Provider rows with share bar, sessions and mark.
  - Stacked bar chart per hour or day (per provider), with axis and tooltips.
  - Share bars: token types (uncached / cache read / cache write / output),
    cost categories, standard vs fast.
  - Breakdown table switchable **by model · by time · by project · by chat**
    (the last two in P3), sortable. Rows link to the chat.
  - Source notices: partial, failed, missing, "N malformed records skipped",
    "Device X not included (offline / needs update)". Deduped by fingerprint.
- **Limits tab:** one block per provider, a column per account, a row per
  window kind. Bar with the pace tick, "62% used · resets Thu 14:00",
  pace label, "runs out in 1d 4h". An "Extra usage: available / used up"
  row appears when the account reports it. States, each with its own copy:

  | State | Shown as |
  |---|---|
  | fresh | "Checked 2 min ago" |
  | stale (probe failed, last good kept) | bars dimmed, "Showing last known usage" |
  | never read | "No limits reported yet" |
  | at 100% | `Limited` tag + "back 14:05" (only while the window is full and not yet reset) |
  | credential expired | "Usage returns after the next session" (never blank) |
  | probe unsupported | "Usage isn't available for this login" / "Update <CLI> to see usage" |
  | needs sign-in | sign-in action |

  Countdowns round minutes **up** (`45m`, `2h 10m`, `3d 4h`). Reset times show
  "14:05" for today, otherwise "Fri 14:05".
- **States:** first-run consent card(s), skeleton while loading, provisional
  dimming, and an empty state ("No usage in this window").
- **Formatting** (shared, `usage_view.rs`):
  - USD with 2 decimals (`<$0.01` for tiny non-zero values).
  - Tokens scaled K/M/B **after** rounding (999,999 → `1M`).
  - Percent clamped so a non-zero share never shows `0%` and a partial share
    never shows `100%`.
  - Hours labelled DST-aware.

### 13.2 Settings → Usage

Settings → Usage, in the Personal group (`apps/zgx/ui/screens/settings/init.luau`):

- enable toggle and retention select;
- per-provider access (Allowed / Denied, with paths);
- download-prices toggle and prices status;
- **Model prices** editor (overrides + "map to" alias);
- **Import file… / Export… / Import folder…**;
- folder list;
- danger zone "Reset usage history".

### 13.3 Elsewhere (P2)

- Provider cards gain pace footers and the `kind` ordering.
- Optional rail ring showing the tightest window of the active account.
  Clicking it opens `/usage?tab=limits`.

### 13.4 Mobile (P5)

A `crates/mobile/src/client_ffi/usage.rs` FFI exposes the merged view model
from `usage_view.rs`. Screens mirror the three tabs.

---

## 14. Plugin API (P4)

- **New op** `usage_summary` in `Agents::call` (`crates/engine/src/plugins/agents.rs:505`):
  - permission `usage.read` (existing);
  - args mirror `UsageSummaryParams`, without `target_device_id` (use the
    existing `device` arg pattern);
  - backed by a new `AgentHost::usage_summary` (`agents.rs:101`), implemented
    in `crates/engine/src/plugin_agents.rs`.
- **New event** `usage.recorded {chat, provider, model, tokens, cost_micros}`:
  - emitted after a scan or live write inserts records linked to a chat,
    coalesced per chat per scan;
  - registered in `EVENTS` / `event_needs` (`agents.rs:21-53`) under
    `usage.read`.
- **SDK and docs:** `zeron.usage_summary{…}` and `zeron.on("usage.recorded")` in
  `apps/zgx/plugins-sdk/zeron.luau`; docs in `apps/zgx/docs/plugins.md`.
- Plugins still never see credentials or log paths.

---

## 15. Testing

- **Fixtures:** `crates/usage/tests/fixtures/{claude,codex,pi,opencode,grok}/`
  hold small, sanitized real logs (no content: text replaced with "…") that
  cover streaming duplicates, advisor iterations, forks, resume, compaction,
  counter reset, a malformed line and an unterminated tail. Golden summaries
  sit next to them.
- **Properties:**
  - full parse ≡ parse-in-chunks with resume;
  - rescan is a no-op;
  - a rewritten file is detected and re-parsed without double counting;
  - import of an export round-trips;
  - importing twice inserts 0.
- **Pricing:** tier selection, cache fallbacks, reported-cost scaling,
  unpriceable names, overrides and aliases.
- **Time:** DST forward and back in `America/New_York` and `Europe/Berlin`;
  a half-hour zone (`Asia/Kolkata`); the 24h window across midnight.
- **Merge:** two devices sharing a fingerprint; a partial owner; contract
  mismatch.
- **Engine integration:** a mock harness emits `SessionStarted` + `Usage`,
  which checks session links, zeron-live records and RPC replies. A
  forwarded `GetUsageSummary` is also covered.
- **UI:** Luau tests under `apps/zgx/ui/tests/usage_*` for formatting, states
  and tab persistence.
- **Perf:** a bench with a generated 1 GB corpus checks the §6.4 budgets in CI
  (nightly).
- **Injected clock.** Scanner triggers, debounce, retention cutoff, probe
  cadence and backoff (§8.4), and the provisional/await protocol all take a
  `Clock` trait. Tests advance it and assert exact probe/scan counts, e.g.
  "59 s → no probe, 60 s → one, failures back off 5/10/20/40/60/60 min",
  and "cancelled ≠ failed".
- **Named race regressions for limits** (§8.2):
  - a stream report during a probe wins for its window;
  - a probe result across sign-out is dropped;
  - a re-created login doesn't inherit old replies;
  - the same email in another organization counts as a different account;
  - an expired window disappears.
- **Fake CLI guard (T2.7).** The fake `claude` used in tests answers
  `get_usage` only if `--no-session-persistence` and `--strict-mcp-config` are
  present, so a probe that loses its safety flags fails CI.
- **Unit table tests:** one per row of §8.1's normalization table.

---

## 16. Risks

| Risk | Mitigation |
|---|---|
| Upstream log formats drift | Tolerant borrowed parsing, a malformed counter shown in the UI, fixtures per CLI version, and a reader version in `parser_state` (a bump forces a re-parse of that provider). |
| Double counting live + native | A static allow-list: zeron-live only for harnesses without a native reader. Natural keys across files. |
| Huge log directories | mtime prefilter, incremental resume, an idle-priority pool, budgets in CI. |
| Session id churn loses attribution | `session_link` keeps every id. Journal backfill. |
| Pricing wrong or stale | Provenance on every number, the seed table, overrides, an early refetch for new models. |
| Privacy concerns | Explicit consent per provider listing paths. Counts only. The price download is a toggle. |
| SQLite contention with the engine | Separate file, a single writer thread, WAL; reads from a pooled reader connection. |
| Plan-usage endpoints are undocumented and change without notice | `status`/`message` on every probe, last good kept as stale, the optional CLI probe (§8.4) as a second path. |
| A CLI probe spends a model turn on an old binary | Version + capability gate cached by binary path + mtime; latch "unsupported". |
| Usage attributed to the wrong login | Results bound to account key + credential fingerprint (§8.2); named regression tests (§15). |

---

## 17. Plan

The task list, dependencies, "done when" criteria, size estimate and the
MVP cut live in [plan.md](plan.md). Decisions and open questions live in
[decisions.md](decisions.md).

---

## 18. Open questions

1. **Default retention:** 92 days, or unlimited? The ledger is small (about
   100 bytes per record, roughly 50 MB per million records).
2. Should the ledger be enabled by default after P1, or opt-in on first visit
   to `/usage`? (The consent flow works either way.)
3. **Top-level `/usage` route** versus only a settings page. This spec
   assumes the route plus the settings page.
4. Should zeron-live also cover Claude/Codex/pi when their logs are missing
   (e.g. `CLAUDE_CONFIG_DIR` on a cloud box Zeron can't read)? That needs a
   per-source "native available" check, not a static list.
5. Should a usage card in the chat header (this chat's tokens and cost) be
   part of P3?
