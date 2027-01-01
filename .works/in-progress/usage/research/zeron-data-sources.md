# Khảo sát: dữ liệu usage Zeron đang có, theo từng harness

> Báo cáo khảo sát gốc, do chat con Pi `deepseek/deepseek-flash` viết ngày 09/12/2026, chỉ đọc code. [← README](../README.md)
> Các kết luận then chốt đã được kiểm lại bằng tay. Số dòng là tại thời điểm khảo sát và có thể đã lệch: tìm theo tên symbol.

# Zeron usage feature — raw data inventory (read-only research)

## 0. Bottom line

Zeron **parses token usage from every harness, then throws it away**. Only *context occupancy* is persisted (`meta.contextUsage` on the chat doc). There is no cost, no cache-token accounting, no per-model attribution, no per-turn/per-day/per-project aggregation, and no import of historical logs.

The chain today:

`harness Frame → AgentEvent::Usage{input_tokens, output_tokens} → engine publish() → run journal (durable, per-chat JSONL) → doc writer → DROPPED (no-op arm)`

- `AgentEvent::Usage` has only two fields — `crates/proto/src/agent.rs:1035-1038`.
- Its doc-writer arm is explicitly a no-op: `crates/harness/../doc/src/parts.rs:668-674` (`AgentEvent::AssistantMessageCompleted | Usage | PlanUsage | ContextUsage | AvailableCommands | UserMessage => {}`).
- It *is* durably logged, by accident: every event is appended to the run journal (`crates/engine/src/sessions.rs:2925-2940` → `crates/engine/src/run_journal.rs:310`), under `<store_root>/journals/<chat_id>.jsonl` (`crates/engine/src/lib.rs:259`). Journals are only deleted for marker files (`run_journal.rs:276-306`), never for chat transcripts — so a local backlog of `Usage` events already exists for recent Zeron runs.
- Context occupancy, by contrast, is fully wired: `AgentEvent::ContextUsage` → `doc.update_context_usage` (`crates/engine/src/sessions.rs:7325-7330`) → `meta.contextUsage` (`crates/doc/src/schema.rs:594-624`) → `TranscriptUpdate.contextUsage` in `WatchDocMessages` (`crates/doc/src/transcript_delta.rs:10-15`, engine test `crates/engine/src/rpc.rs:7909-7936`) → client snapshot `crates/client/src/session/snapshot.rs:67` → context ring.

This was a deliberate scope cut in the Loro rewrite: *"EXCLUDED (token usage display): WatchUsage RPC, UsageStats/UsageDay, backend usage aggregation, profile heatmap/hero/stats, per-message token columns, doc `tokens` field. Kept as separate concern: agent-account RATE-LIMIT usage meters … and the Usage AgentEvent passthrough (harness-level, not persisted)"* — `docs/research/feature-inventory.md:249-252`, also `:146` ("WatchMessages, WatchUsage DROPPED") and `:155` ("Usage (kept as event, not displayed)").

---

## 1. crates/harness — what each adapter actually receives

### Internal types (the ceiling on everything else)

| Type | Fields | File:line |
| --- | --- | --- |
| `AgentEvent::Usage` | `input_tokens: u64, output_tokens: u64` | `crates/proto/src/agent.rs:1035-1038` |
| `AgentEvent::ContextUsage` | `tokens: Option<u64>, window: Option<u64>` | `crates/proto/src/agent.rs:1024-1027` (struct also `:1345-1352` with `fraction()`) |
| `AgentEvent::PlanUsage` | `windows: Vec<AgentUsageWindow>, plan_label: Option<String>` | `crates/proto/src/agent.rs:1029-1033` |
| `AgentUsageWindow` | `label, used_fraction: f32, resets_at: Option<DateTime<Utc>>` — **fractions only, no absolute tokens** | `crates/proto/src/entities.rs:1544-1548` |
| `AgentEvent::SessionStarted` | `harness, model, tools, cwd, session_id, assistant_message_id` | `crates/proto/src/agent.rs:966-976` |

No event carries: cache-read/cache-write split, reasoning tokens, `cost_usd`, per-event model id, or a turn id.

### Claude Code (`crates/harness/src/claude/`)

Wire types are the choke point:
- `MessageBody.usage` is **untyped** `Option<Value>` (`wire.rs:144-148`), plus `message.model` (`:145`).
- `ResultFrame.usage` deserializes into `UsageBody { input_tokens, output_tokens }` **only** (`wire.rs:253-257`) — cache_read/cache_creation/output details in the result frame are silently discarded by serde.
- `ResultFrame.model_usage: BTreeMap<String, Value>` (`wire.rs:221`) — the per-model billing block (`modelUsage`) is kept as raw JSON and *used only for `contextWindow`* (`normalize.rs:1239-1261`).
- `MessageFrame` captures `uuid`, `parent_tool_use_id`, `error`, `isMeta`, `toolUseResult` (`wire.rs:130-142`) — it does **not** capture `message.id`, `requestId`, `timestamp`, or `cwd`.
- `RateLimitFrame/RateLimitInfo` (`wire.rs:187-217`): `status`, `rateLimitType`, `overageStatus`, `isUsingOverage`, `overageInUse` — **no `resetsAt`, no utilization %**.

Parsing:
- **Per-turn billing tokens**: `Frame::Result` → `AgentEvent::Usage { input_tokens: f.usage.input_tokens, output_tokens: f.usage.output_tokens }` (`normalize.rs:1262-1266`), pushed just before `Done` (`:1335`).
- **Context occupancy**: each parent `assistant` frame → `ContextUsage { tokens: input + cache_read_input_tokens + cache_creation_input_tokens, window: None }` (`normalize.rs:1110-1129`); capacity comes later from `modelUsage[model].contextWindow` (`normalize.rs:1255-1260`). Compaction boundary → `ContextUsage{post_tokens}` (`normalize.rs:975-987`).
- **Rate limits**: `Frame::RateLimit` is used *only* to synthesize a human error string ("Claude five_hour limit reached…"), deduped by `limit_shown` (`normalize.rs:1200-1210`); `resetsAt` is never parsed and no `PlanUsage` is emitted. `error:"rate_limit"`/HTTP 429 handling is message-only (`normalize.rs:1132-1155`, `:951-960`).
- **Model**: `self.last_model` from `message.model` (`normalize.rs:1108`) — used for the context-window lookup, not attached to `Usage`.

Disposition: `Usage` reaches the journal then is dropped. `rate_limit_event` data is dropped entirely; plan usage for Claude only ever arrives out-of-band via HTTP (§3).

**Existing on-disk reader (reusable for import)**: `Normalizer::restore_spawns` already scans `<CLAUDE_CONFIG_DIR|~/.claude>/projects/*/<session_id>.jsonl` and parses `type: user|assistant` lines (`normalize.rs:604-670`); `ForkTail` tails `<claude_root>/projects/<proj>/<session>/subagents/agent-<task>.jsonl` using the generic `TailReader` (`crates/harness/src/claude/fork_tail.rs:22-65`, `crates/harness/src/jsonl_tail.rs:1-40`). Both are exactly the import plumbing needed.

### Codex (`crates/harness/src/codex/`)

- `thread/tokenUsage/updated` → two parsers:
  - `usage_event` reads **`tokenUsage.last.inputTokens/outputTokens` only** (`normalize.rs:259-270`) — `last.cachedInputTokens`, `last.reasoningOutputTokens`, and the entire **cumulative `total`** block are discarded.
  - `context_usage_event` reads `last.totalTokens` (or input+output) + `modelContextWindow` (`normalize.rs:272-291`); a test pins "latest call, never the thread total" (`normalize.rs:1505-1533`).
  - Dispatch: `codex/mod.rs:1989-1995`; the `Usage` event is buffered in `pending_usage` and flushed at `turn/completed` (`mod.rs:2033-2037`) or `turn/failed` (`mod.rs:2111-2115`).
- `account/rateLimits/updated` → `merge_rate_limits` into a task-local `Option<Value>` (`normalize.rs:206-217`, `mod.rs:2207-2209`). That value is consumed **only** to phrase error text / reset countdowns: `limit_reset_in` reads `primary|secondary.usedPercent >= 100` and `resetsAt` (`normalize.rs:170-200`), used by `codex_error_text`/`turn_error_message`/`error_notice` (`mod.rs:2039, 2141, 2194`). No `PlanUsage` event, no persistence.
- Model: `SessionStarted{model}` + `turn/start{model}`; the `token_count`-style payload has no model id, so per-event model attribution isn't currently possible live.
- `thread/resume` reads rollout files (`mod.rs:1135-1150`); error strings prove the layout `<codex_home>/sessions/YYYY/MM/DD/rollout-*.jsonl` (`mod.rs:3139`, `:3165-3170`). No code enumerates that directory.

Protocol shape (repo-documented): `turn/completed{usage}` and `thread/tokenUsage/updated` — `docs/research/harness.md:47-50`.

### pi (`crates/harness/src/pi/`)

- `message_end` → `message.usage` with `input`, `output`, `cacheRead`, `cacheWrite` (`normalize.rs:87-100`):
  - `AgentEvent::Usage { input_tokens: input + cacheRead + cacheWrite, output_tokens: output }` — **the cache split is summed away**, and `usage.totalTokens` / `usage.cost` (which pi writes) are ignored.
  - `ContextUsage { tokens: input + output, window: self.window }`.
- `window` from `state.model.contextWindow` (`mod.rs:722`, refreshed `mod.rs:919`); `compaction_end` → `estimatedTokensAfter` (`normalize.rs:160-167`).
- No `PlanUsage`, no rate limits (pi plan usage comes from the engine's keyed upstream probes).
- Sessions: Zeron validates the native header `{"type":"session","id":…}` (`sessions.rs:198-217`), records `sessionId → absolute sessionFile` in `PI_CODING_AGENT_DIR/zeron-sessions/<sha256(id)>.json` (`sessions.rs:26-32`, `:51-61`), falls back to `~/.pi/pi-acp/session-map.json` and to scanning `<agent>/sessions` + configured `sessionDir` for `*.jsonl` (`sessions.rs:126-180`). Documented in `docs/pi.md:14-21`.
- Design note already recorded: *"Consume usage and model information directly. Distinguish context occupancy, cumulative usage, and cost."* — `docs/research/pi-rpc.md:24`.

### OpenCode (`crates/harness/src/opencode/`)

- `message.updated` → `info.tokens` (`input`, `output`, `cache.read`, `cache.write`, `total`) and `info.cost`:
  - `ContextUsage`: `tokens.total` or input+output+cache.read+cache.write; `window` from the advertised provider catalog `model.limit.context` (`mod.rs:2645-2672`, catalog map built at `mod.rs:1788-1804`, resolution `:4897-4960`).
  - `Usage`: **input/output only** (`mod.rs:3387-3402`) — `cost` and cache counts dropped.
- Catalog deserialization drops pricing: `ProviderModel` only keeps `limit` and `variants` (`mod.rs:1288-1296`), yet the payload carries `cost` per model — its own test fixture proves the field exists and is ignored (`opencode/tests.rs:980-982`).

### ACP family: Devin, Grok, Hermes, Fx, Antigravity (`crates/harness/src/acp/`)

- `session/prompt` response `usage.{inputTokens,outputTokens}` (or `_meta`) → `AgentEvent::Usage` (`acp/mod.rs:4810-4824`).
- `session/update` → `usage_update` with `used` + `max|limit|size|contextWindow` → `ContextUsage` (`acp/normalize.rs:658-669`).
- No cost, no cache split, no rate-limit/plan data on the wire. Plan usage for these harnesses comes from HTTP probes (§3).

### Cursor (`crates/harness/src/cursor/`)

- Shim `usage` frame → `Usage{input, output}` (`mod.rs:1046-1049`), no context, no cost.
- `Done.session_id` is `None` (`mod.rs:1057-1070`) → **no native session id is recorded**, so Cursor chats can't be attributed to on-disk session files.
- `docs/context-usage.md:18` states the pinned SDK exposes billed per-turn counts, not context occupancy.

### Muse (`crates/harness/src/muse/`)

The only harness that emits live plan usage:
- `usage/changed` → `PlanUsage { windows, plan_label: tier }` (`session.rs:533-540`)
- `session/tokenUsage` → `Usage { promptTokens|usage.inputTokens, usage.outputTokens }` (`session.rs:617-627`)
- `session/contextUsage` → `ContextUsage { usedTokens, windowTokens }` (`session.rs:628-634`)
- `usage/read` RPC for on-demand account usage (`account.rs:155-162`).

### Disposition summary (engine side)

| Event | Where it goes |
| --- | --- |
| `Usage` | journal (`sessions.rs:2925-2940`) → doc writer no-op (`doc/src/parts.rs:668-674`). Never persisted, never shown. |
| `ContextUsage` | `doc.update_context_usage` + `continue` (`sessions.rs:7325-7330`) → `meta.contextUsage` (single atomic value, overwritten every turn) |
| `PlanUsage` | `registry.record_plan_usage` + `continue` (`sessions.rs:7309-7320`) → only Muse persists it (`agent_accounts/muse.rs:430-441`); every other environment is a no-op (`registry.rs:146-153`) |

---

## 2. crates/engine — where turn results live (and where usage could live)

**There is no relational per-turn table.** Storage is Loro CRDT docs:

- `crates/sync/src/store.rs:43-116` — the full migration set: `snapshots`, `processed_commands`, `chat_outbox`, `chat_sync_jobs`, `sync_job_clock`, `chat_inbox`, `held_sends`, `snapshot_deltas`, `row_deltas`, `sidecar_blobs`. No usage table. DB file `docs.sqlite3` (`store.rs:441`).
- The only other SQLite tables in the repo are PR-review (`crates/engine/src/change_request_store.rs:242-262`) and cloud edge migrations (`edge/migrations/*.sql`) — client-side provider-usage bills, unrelated.
- Chat transcript entries: `SessionMessageEntry { id, role, parts, created_at, device_id, status, continuation_of, duration_ms }` (`crates/doc/src/schema.rs:31-43`). **No usage field.** `duration_ms` is a dead field — only ever set to `None` in production (`crates/engine/src/sessions.rs:4921, 8480, 9591, …`) and to `Some(1_000)` in a test (`crates/engine/src/rpc.rs:8016`).
- `MessagePart` variants (`crates/doc/src/parts.rs:201-290`) include no usage/token part.
- Session meta keys written today: `chatId`, `schemaVersion` (`schema.rs:562-565`), `contextUsage` (`:594-624`), `forkHistorySession` (`:635-641`), `providerSwitched` (`:647-650`), `sentBy` (`:653-656`).
- Per-chat native session mapping: registry doc chat row `harnessSessionId` / `harnessSessionCwd` / `harnessSessionHarness` (`crates/doc/src/workspace.rs:354-369`, written through `crates/engine/src/workspace_host.rs:784-798`, read `:800-818`), plus `spaceId`/`cwd` on the same row (`workspace.rs:201-233`).

**`docs/context-usage.md` implementation status: fully implemented** — normalization per harness (`docs/context-usage.md:14-18`), atomic `meta.contextUsage` with partial-merge semantics and zero-capacity guard (`:21-24`), transport via existing doc sync + `TranscriptUpdate` (`:27-30`), no polling/provider calls (`:31`). The ring thresholds (75% amber / 90% red) are UI-side (`apps/zgx/ui/ds/context_usage.luau:37-45`).

**Only context history is missing**: because `meta.contextUsage` is one value, there is no time series — even context occupancy cannot be charted retroactively.

---

## 3. crates/proto + RPC + `agent_accounts/usage.rs` — plan/rate-limit usage today

### Exposed types & RPC
- `AgentAccount { plan_label, usage_windows: Vec<AgentUsageWindow>, usage_fetched_at, usage_error, codex_reset_credits, … }` — `crates/proto/src/entities.rs:1420-1446`; snapshot `AgentAccountsSnapshot { accounts, warnings }` `:1484-1487`.
- RPC constants: `LIST_AGENT_ACCOUNTS` (`crates/rpc/src/lib.rs:191`), `CLOUD_USAGE` (`:228`). Params `{ forceUsage?: bool }` (`crates/engine/src/rpc.rs:513-516`), handler `crates/engine/src/rpc.rs:5831-5838`.
- **There is no usage/aggregation RPC.** `CloudUsage` is unrelated: it's Zeron-cloud credits (`crates/proto/src/cloud.rs:205-225`, `crates/engine/src/cloud_client.rs:522-552`).

### What is fetched, from where, with which auth

`probe_usage` dispatch (`crates/engine/src/agent_accounts.rs:4834-4862`):

| Harness | Endpoint | Auth source | Parser |
| --- | --- | --- | --- |
| Claude Code (OAuth) | `https://api.anthropic.com/api/oauth/usage` (`agent_accounts.rs:49`), headers `Authorization: Bearer`, `anthropic-beta: oauth-2025-04-20` (`:4925-4938`); 401 → credential-file refresh then retry (`:4897-4923`) | `~/.claude/.credentials.json` → `claudeAiOauth.accessToken` (`:181`, `:4905-4909`); macOS Keychain service (`:108-160`) | `plan_usage::claude` — `five_hour`/`seven_day` `utilization` + `resets_at` (`crates/proto/src/plan_usage.rs:123-135`) |
| Claude Code (API key) | `<base>/usage` with `x-api-key`; 404 ⇒ unsupported (`agent_accounts.rs:4864-4895`) | api-key slot | same |
| Codex | `https://chatgpt.com/backend-api/wham/usage` (`:56`), `chatgpt-account-id` header (`:4953-4965`), workspace cross-check + `rate_limit_reset_credits` (`:4966-5010`) | `~/.codex/auth.json` → `tokens.access_token/account_id` (`:185`, `:4941-4952`) | `plan_usage::codex` — `rate_limit.primary_window/secondary_window.used_percent`, `limit_window_seconds`, `reset_at`, `plan_type` (`plan_usage.rs:137-170`) |
| Cursor | SDK/plan endpoints (`cursor_bucket_windows`, `cursor_grok_window` `agent_accounts.rs:7091-7125`) | `~/.cursor/sdk/auth.json` | — |
| Grok | `https://cli-chat-proxy.grok.com/v1/billing?format=credits` (`agent_accounts/usage.rs:7`, request `:87-99`) | `~/.grok/auth.json` (`stores.rs:15-17`, `:624`), refresh on 401 (`usage.rs:101-140`) | `grok_usage_snapshot` (`usage.rs:572-612`) |
| Devin | `SeatManagementService/GetUserStatus` (`usage.rs:10`, `:169-228`) | `~/.local/share/devin/credentials.toml` (`stores.rs:20-46`) | `devin_usage_snapshot` (`usage.rs:613-686`) |
| Antigravity | `daily-cloudcode-pa` / `cloudcode-pa` quota (`usage.rs:12-13`, `:230-433`) | Gemini/`~/.gemini` + keychain (`stores.rs`, `agent_accounts.rs:126-140`) | `plan_usage::antigravity` (`plan_usage.rs:17-91`) |
| Opencode / Pi / Hermes | upstream of `auth.json` provider (`usage.rs:435-511`) → OpenAI wham usage, Anthropic `/api/oauth/usage`, Copilot `/copilot_internal/user`, Nous portal (`:513-570`) | `~/.local/share/opencode/auth.json` (`stores.rs:48-50`), `$PI_CODING_AGENT_DIR/auth.json` (`stores.rs:52-54`, `:670`), `~/.hermes/auth.json` (`stores.rs:56-66`) | `codex_usage_snapshot`, `claude_usage_windows`, `copilot_usage_snapshot` (`usage.rs:687-790`) |
| Muse | harness RPC `usage/read` (`crates/harness/src/muse/account.rs:155-162`) + live `usage/changed` | Muse login | `MuseUsage::parse` |
| Claude *gateway* | `schema == "zeron.claude-usage.v1"` (key credits + requests/month) | gateway config | `plan_usage::claude_gateway` (`plan_usage.rs:93-121`) |
| Cloud vault | client-side `GET /vault/accounts/{provider}/{slot}/usage` → `plan_usage::from_reply` (`crates/client/src/cloud.rs:340-356`) | cloud session | same parsers |

Refresh/caching: probes run only on `forceUsage` (`agent_accounts.rs:945-959` → `refresh_usage` `:4758-4814`), results cached in-memory and persisted to `<data_dir>/agent-accounts/usage-cache.json` (`:198-200`, `:4824`, loaded `:700-710`). UI polls with `forceUsage` on a 5-minute cadence and a 30 s floor (`apps/zgx/src/agents.rs:2037-2038`, `:921-922`, `:1124`).

Harness-emitted plan usage (`PlanUsage`) is throttled and pushed to the cloud credential broker: `crates/engine/src/credentials.rs:2799-2809` → `report_usage` (`:2817-2835`, gap 10 s / same-body 60 s).

**Key limitation for the feature**: these windows are *fractions + reset times*. No token counts, no cost, no per-model split. Plan-level token/cost history cannot be derived from them.

---

## 4. Client UI — what usage info is visible today

| Surface | Data | File:line |
| --- | --- | --- |
| Composer context ring (per selected chat) | `context_tokens`/`context_window` from the chat record | `apps/zgx/src/chat.rs:7087-7088`; consumed in `apps/zgx/ui/screens/chat/composer.luau:1136-1142` |
| Ring drawing, thresholds, "12,345 of 200,000 · 187,655 left", amber 75%/red 90% | `ContextUsage` | `apps/zgx/ui/ds/context_usage.luau:1-60` |
| Live context updates from the doc watch | `frame.contextUsage` | `apps/zgx/src/chat.rs:3390-3393` |
| Agent/account panel: provider cards with plan meters ("Session/Week", resets wording) | `usageWindows`, `planLabel`, `usageFetchedAt`, `usageError` | `apps/zgx/src/agents.rs:1879-1910`, `:1662-1680`, `:1880-1895`; bars in `apps/zgx/ui/ds/provider_card.luau:85-110`, `:320-370` |
| Codex reset-credit consumption UI | `codexResetCredits` | `apps/zgx/src/agents.rs:1870-1880`, `:2063-2090` |
| Cloud credits/billing usage (unrelated to tokens) | `CloudUsage` days/credits/balance | `apps/zgx/src/cloud.rs:65-71`, `:265`; `apps/zgx/ui/account/cloud.luau` |
| Mobile transcript snapshot | `ContextUsage { tokens, window }` | `crates/mobile/src/client_ffi/session.rs:201-204`, `:337-341` |
| Client session snapshot | `context_usage` | `crates/client/src/session/snapshot.rs:67`, `crates/client/src/session/mod.rs:485`, `:603` |

Nothing anywhere shows tokens per turn, per chat, per project, per model, or per day. No cost is displayed; no price table exists in the repo (`rg -i price|pricing|per_million` → only `crates/proto/src/annotation.rs`, unrelated).

---

## 5. Local log formats for IMPORT

### 5a. Claude Code — `~/.claude/projects/<slug>/<sessionId>.jsonl`

Repo-verified facts:
- Path shape and `<sessionId>.jsonl` naming: `crates/harness/src/claude/normalize.rs:622-629`; root from `CLAUDE_CONFIG_DIR` else `~/.claude` (`crates/harness/src/claude/refresh_lock.rs:11-30`, `crates/harness/src/model_context.rs:39-46`).
- Subagent transcripts at `<sessionId>/subagents/agent-<taskId>.jsonl`: `crates/harness/src/claude/fork_tail.rs:26-33`, located by scanning all project dirs (`:55-65`).
- Line `type` values consumed: `user`, `assistant` (plus `system`, `result` on the stream): `normalize.rs:648-662`, `wire.rs:340-360`.
- Usage keys present on `message.usage`: `input_tokens`, `cache_read_input_tokens`, `cache_creation_input_tokens` (`normalize.rs:1110-1126`), plus `output_tokens` (`wire.rs:253-257`).
- `message.model` present per assistant entry (`wire.rs:145`); `uuid` present (`wire.rs:131`).
- Dedup use of `uuid` for replayed fork frames: `normalize.rs:813-826`, `:1043`.

External knowledge (not verifiable in this repo — label: **K**):
- Additional on-disk fields: `uuid`, `parentUuid`, `sessionId`, `timestamp` (ISO-8601), `cwd`, `gitBranch`, `version`, `isSidechain`, `type:"summary"|"system"`, and `message.id` + `requestId`.
- **Cost is not in the file.** Cost only exists in the live `result` stream frame as `total_cost_usd` (and `modelUsage[*].costUSD`), which Zeron currently discards (`wire.rs:219-221`, `:253-257`). Historical cost must therefore be *computed* from a price table.
- Dedup pitfalls: the CLI rewrites one logical message several times while streaming blocks, so the same `message.id`/`requestId` appears on multiple lines — dedup by `message.id` (fallback `requestId`); `isSidechain:true` lines are subagent traffic (Zeron excludes children from context measurement: `docs/context-usage.md:14`); `--resume`/`--fork-session` copies prior history into the new file, so summing whole files across a session family double counts — dedup by `message.id` globally per project.

### 5b. Codex — `<CODEX_HOME>/sessions/YYYY/MM/DD/rollout-<ts>-<threadId>.jsonl`

Repo-verified facts:
- `CODEX_HOME` default `~/.codex` (`crates/engine/src/agent_accounts.rs:142`); rollout layout proven by `thread/resume` error text `/h/sessions/2026/10/23/rollout-x.jsonl` (`crates/harness/src/codex/mod.rs:3139`, `:3165-3170`); resume path `:1135-1150`.
- Live equivalents of the file's usage block: `tokenUsage.last.{inputTokens,outputTokens,totalTokens}` + `total` + `modelContextWindow`, both snake/camel spellings (`crates/harness/src/codex/normalize.rs:259-291`), and `rateLimits.primary|secondary.{usedPercent,resetsAt}` (`:170-217`).

External knowledge (**K**):
- Records: `session_meta` header (`{id, timestamp, cwd, originator, cli_version, instructions}`), `turn_context` (`model`, `effort`, `cwd`), `event_msg` with `payload.type == "token_count"` and `info.{total_token_usage,last_token_usage,model_context_window}`, `response_item` (messages/function calls), plus `rate_limits` snapshots on the token_count payload.
- Counters are **cumulative per rollout** (`total_token_usage`), with `last_token_usage` as the per-call delta; `cached_input_tokens` and `reasoning_output_tokens` are separate fields.
- Dedup pitfalls: `token_count` is emitted many times with an unchanged cumulative total (never sum totals); a thread that is resumed keeps one rollout file and one counter, but `thread/fork` creates a new rollout whose counter starts at 0 while the transcript is copied — attribute by thread id, not by file; compaction does not reset the counter.

### 5c. pi — `~/.pi/agent/sessions/<escaped-cwd>/<timestamp>_<sessionId>.jsonl`

Repo-verified facts:
- Header validated as `{"type":"session","id":<sessionId>}` (`crates/harness/src/pi/sessions.rs:204-217`); session search roots `<agent>/sessions` plus any configured `sessionDir` (`:132-143`); agent dir `$PI_CODING_AGENT_DIR` else `~/.pi/agent` (`:20-24`, `crates/engine/src/agent_accounts/stores.rs:52-54`).
- `message.usage` fields read: `input`, `output`, `cacheRead`, `cacheWrite` (`crates/harness/src/pi/normalize.rs:87-96`); `model.contextWindow` from state (`crates/harness/src/pi/mod.rs:722`, `:919`); `message_end.stopReason/errorMessage` (`normalize.rs:60-64`).

External knowledge (**K**):
- Entry tree with `id`/`parentId`/`timestamp`, types `session | message | model_change | thinking_level_change | custom | compaction`.
- Assistant usage also carries `totalTokens` and `cost: {input, output, cacheRead, cacheWrite, total}` — **pi is the only harness whose logs already contain per-message cost**.
- Dedup pitfalls: the file is a tree, not a log — compaction and branches leave orphaned children, so walk from the last leaf via `parentId`; never sum every line.

### 5d. Other harnesses (**K**, low confidence / likely unusable)
- OpenCode persists sessions in a local SQLite DB (`~/.local/share/opencode/opencode.db`, `message` rows contain `tokens` + `cost`); Zeron's own adapter drops `cost` live (`crates/harness/src/opencode/mod.rs:3387-3402`).
- Cursor: SDK-managed, no stable public transcript; Zeron records no session id for Cursor (`cursor/mod.rs:1057-1070`).
- Grok/Hermes/Devin/Fx/Antigravity: ACP agents with vendor-private storage; Zeron holds only the live ACP wire.

---

## 6. How Zeron maps chats → native session files

| Mechanism | File:line |
| --- | --- |
| `SessionStarted{session_id, cwd}` and `Done{session_id}` → `remember_harness_session(chat_id, session_id, cwd, harness)` | `crates/engine/src/sessions.rs:7823-7841` (also crash-recovery path `:2433-2437`) |
| Persisted on the chat row as `harnessSessionId` / `harnessSessionCwd` / `harnessSessionHarness` | `crates/doc/src/workspace.rs:354-369` via `crates/engine/src/workspace_host.rs:784-798`; read back `:800-818`, fallback to journal `sessions.rs:3944-3975` |
| Chat → project attribution: `spaceId` on the same row, plus `cwd` | `crates/doc/src/workspace.rs:201-233` |
| pi explicit id→file map | `~/.pi/agent/zeron-sessions/<sha256(sessionId)>.json` (`crates/harness/src/pi/sessions.rs:26-32`, `:51-61`), legacy `~/.pi/pi-acp/session-map.json` (`:30`, `:126-131`) |
| Claude/Codex: no map — file must be located by session id under `projects/*` (Claude, already implemented `normalize.rs:622-629`) or `sessions/YYYY/MM/DD/rollout-*` (Codex, not implemented) |
| Vault/model-context credentials give the same roots an importer needs | `crates/engine/src/agent_accounts.rs:108-200`, `crates/harness/src/model_context.rs:33-70` |

Consequence: for Claude, Codex, pi, and every ACP harness, Zeron *already stores* the exact native session id needed to attribute imported usage to a chat, and the chat row carries `spaceId` (project) + `cwd` + harness. Cursor is the exception.

Precedent for a one-shot importer with markers: `crates/engine/src/local_import.rs:113-200` (`Marker` file, `imported_before`, `record_import`, corrupt-marker-aside).

---

## 7. Availability matrix

Legend: **L** = available live (already parsed) · **LD** = in harness memory/logs but discarded · **D** = derivable from on-disk logs (importable) · **N** = not available · **U** = unusable/partial.

| Harness | Token usage (in/out) | Cache read / write | Cost | Model id | Rate limits / plan windows | Context occupancy |
| --- | --- | --- | --- | --- | --- | --- |
| **Claude Code** | **LD** live (`Usage` 2 fields, `normalize.rs:1262`) · **D** from `projects/*.jsonl` (`message.usage` incl. cache, `normalize.rs:1110`) | **LD** parsed for context (`normalize.rs:1112-1127`) · **D** on disk · not in `Usage` | **N** live data (result `total_cost_usd`/`modelUsage.costUSD` not parsed, `wire.rs:219-221`) · **D** only cost-free history + own price table | **LD** `message.model` (`wire.rs:145`) used only for window · **D** on disk | **U** live: `rate_limit_event` → text only, no `resetsAt` (`wire.rs:193-206`, `normalize.rs:1200-1210`) · **L** plan windows via HTTP `api.anthropic.com/api/oauth/usage` (`agent_accounts.rs:49`, `plan_usage.rs:123`) — fractions only | **L** persisted (`normalize.rs:1110-1129` + `modelUsage.contextWindow`) |
| **Codex** | **LD** `tokenUsage.last` in/out (`normalize.rs:259`) · `total` (cumulative) also dropped · **D** `rollout-*.jsonl` token_count totals | **LD** `last.cachedInputTokens` dropped · **D** on disk | **N** (no cost anywhere) — price table only | **U** `SessionStarted{model}` only; rollout `turn_context.model` **D** | **U** live `account/rateLimits/updated` held in memory for error text only (`normalize.rs:206`, `mod.rs:2207`) · **L** plan via `chatgpt.com/backend-api/wham/usage` primary/secondary (`plan_usage.rs:137`) · **D** `rate_limits` in rollout | **L** `last.totalTokens` + `modelContextWindow` (`normalize.rs:272`) |
| **pi** | **LD** in/out/cacheRead/cacheWrite summed into 2 fields (`normalize.rs:87-100`) · **D** on disk with `totalTokens` | **LD** summed away · **D** on disk | **N** live (`usage.cost` ignored) · **D** **cost present per message in the session file** | **U** `SessionStarted{model}`; session file `model_change` entries **D** | **U** none live · **L** via upstream key probe (`usage.rs:435-511`) | **L** `model.contextWindow` (`mod.rs:722`) |
| **OpenCode** | **LD** in/out (cache in context only, `mod.rs:3387-3402`) · **D** in its SQLite DB | **LD** read/write parsed for context (`mod.rs:2648-2652`) · **D** DB | **LD** `info.cost` on the wire, ignored · **D** DB | **U** provider/model id present in event (`mod.rs:2666-2671`) but not attached to `Usage` | **U** live none · **L** via OpenCode auth.json upstream probe (`usage.rs:435-511`) | **L** catalog `model.limit.context` (`mod.rs:1788-1804`) |
| **Devin / Grok / Hermes / Fx / Antigravity (ACP)** | **LD** prompt `usage.inputTokens/outputTokens` (`acp/mod.rs:4810-4824`) · **D** vendor-private | **N** | **N** (Devin has a plan/credit snapshot only) | **U** model from config/catalog; not per usage event | **U** live none · **L** via HTTP probes (Devin seats, Grok billing, Antigravity quota, Copilot/Nous, `usage.rs`) · **L** Antigravity live `PlanUsage`? no — HTTP only | **L** `usage_update.used` + capacity (`acp/normalize.rs:658`) |
| **Muse** | **LD** `session/tokenUsage` (`session.rs:617`) | **N** | **N** | **U** | **L** live `usage/changed` → `PlanUsage` (`session.rs:533`) + persisted for the active account (`agent_accounts/muse.rs:430`) | **L** `session/contextUsage` (`session.rs:628`) |
| **Cursor** | **LD** shim `usage` in/out (`cursor/mod.rs:1046`) | **N** | **N** | **U** | **L** plan via Cursor endpoints (`agent_accounts.rs:7091-7125`) | **N** (`docs/context-usage.md:18`) |

Cross-cutting: **no harness** reports reasoning-token or web-search counts today; only OpenCode/pi have them available-but-dropped.

---

## 8. Gaps to close (ordered by leverage)

**A. Data model (blocking)**
1. `AgentEvent::Usage` is structurally too small (`crates/proto/src/agent.rs:1035-1038`). Needs an additive shape: `{input, output, cache_read, cache_write, reasoning, model, at, cost_usd?}`. Because it's a serde enum shared with mobile/old clients, extend additively (defaulted fields) rather than replacing.
2. No persisted home for per-turn usage. Cleanest fit: an optional `usage` block on `SessionMessageEntry` (`crates/doc/src/schema.rs:31-43`) alongside the already-scaffolded `duration_ms`, plus an aggregate index. There is no SQL table to put it in, and journals are not a query surface.
3. No price table anywhere in the repo. Claude historical cost is *unrecoverable* from logs, so cost must be computed from a model→price map (OpenCode's `/provider` payload already carries `cost` per model but `ProviderModel` drops it — `opencode/mod.rs:1288-1296`, fixture `opencode/tests.rs:982`).

**B. Harness parsing losses (cheap wins)**
4. Claude: `UsageBody` drops cache tokens (`wire.rs:253-257`) → per-turn billing input is undercounted by the cache volume. `modelUsage` per-model block (`wire.rs:221`) and `result.total_cost_usd` are untyped/unparsed; framing `modelUsage` would give per-model tokens *and* cost for free.
5. Claude: `RateLimitInfo` lacks `resetsAt` (`wire.rs:193-206`), so even the blocked-window data is thrown away; `rate_limit_event` should feed `PlanUsage`.
6. Codex: `total` (cumulative thread usage), `cachedInputTokens`, `reasoningOutputTokens` are dropped (`normalize.rs:259-270`); `account/rateLimits/updated` should feed `PlanUsage` instead of only error text (`normalize.rs:206-217`).
7. pi: `usage.cost` and `usage.totalTokens` ignored (`normalize.rs:87-100`) — free per-message cost.
8. OpenCode: `info.cost` ignored (`mod.rs:3387-3402`).
9. No harness emits a per-turn model id with usage; `SessionStarted.model` may be stale after a mid-chat model switch.

**C. Engine/aggregation**
10. `AgentEvent::Usage` is a no-op in the doc writer (`doc/src/parts.rs:668-674`); needs a real handler that stamps the current assistant message (`assistant_message_id` is available in the run loop).
11. `PlanUsage` is a no-op for everything but Muse (`registry.rs:146-153`, `agent_accounts/muse.rs:430`), so Claude/Codex in-session limit updates vanish.
12. `meta.contextUsage` is a single overwritten value → no context time series.
13. No aggregation RPC. `ListAgentAccounts` (`crates/rpc/src/lib.rs:191`) only carries plan fractions (`entities.rs:1432`). Needs e.g. `UsageSummary{from,to,groupBy}` returning per-day/per-chat/per-project/per-model rows, plus a `WatchUsage`-style stream if live totals are wanted.
14. Journals already hold `Usage` events per chat (`sessions.rs:2925-2940`, `run_journal.rs:310`) — a one-time backfill for recent Zeron activity is possible without touching harnesses.

**D. Import**
15. No importer for native logs. Reusable pieces: Claude project-dir scan (`normalize.rs:604-670`) + `TailReader` (`jsonl_tail.rs`), pi header validation (`pi/sessions.rs:204-217`), the marker/idempotence pattern (`local_import.rs:113-200`).
16. Codex rollouts are never enumerated anywhere in the repo (only parsed out of `thread/resume` error strings, `codex/mod.rs:3139`).
17. Attribution keys exist for Claude/Codex/pi/ACP (`harnessSessionId`, `doc/workspace.rs:354-369`) but **not for Cursor** (`Done.session_id: None`, `cursor/mod.rs:1057-1070`) — Cursor usage cannot be attributed to a chat.
18. Pi-launched-by-Zeron sessions are written under the plain pi session dir (Zeron only passes `--session-dir` when recreating an empty session, `pi/sessions.rs:90-120`), so import must scan both `~/.pi/agent/sessions` and any configured `sessionDir`.

**E. UI**
19. Only a context ring and plan fractions exist (`apps/zgx/ui/ds/context_usage.luau`, `apps/zgx/ui/ds/provider_card.luau:85-110`). No tokens/cost/day/project/model surfaces; the mobile FFI exposes only `ContextUsage` (`crates/mobile/src/client_ffi/session.rs:201-204`).

**Dedup rules the importer must implement** (from §5): Claude → unique `message.id` (fallback `requestId`), exclude `isSidechain`, dedupe across resumed/forked files; Codex → never sum cumulative `total_token_usage`, use last value or `last_token_usage` deltas, key by thread id; pi → walk the `parentId` tree from the last leaf, sum unique message ids.