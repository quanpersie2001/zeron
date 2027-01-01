# Khảo sát: usage trong reina-zeron

> Báo cáo khảo sát gốc, do chat con Pi `deepseek/deepseek-flash` viết ngày 09/12/2026, chỉ đọc code. [← README](../README.md)
> Các kết luận then chốt đã được kiểm lại bằng tay. Số dòng là tại thời điểm khảo sát và có thể đã lệch: tìm theo tên symbol.

# Usage in `reina-zeron/zeron` — deep dive

All paths are relative to `reina-zeron/zeron/` unless prefixed with `../zeron/` (the current repo, `./zeron`). Facts are from reading the code; I did not run anything.

---

## 1. Data model

There are **three separate usage domains** that never share a store:

### (a) Token/cost usage from local agent transcripts — "the Usage page"

`crates/proto/src/usage.rs:5-14` `UsageSummary { hourly, periods: Vec<i64>, until_ms, buckets, sessions, prices_loaded }`

- `crates/proto/src/usage.rs:16-23` `UsageTokens { uncached_input, cached_input, cache_write, output }` (u64 each; `total()` = sum of all four, `:26-28`). Note the four are **disjoint**: cached input is split out, cache write is its own bucket.
- `crates/proto/src/usage.rs:38-49` `UsageBucket { period: usize, harness, model: String, tokens, cost_usd: f64, cache_savings_usd: f64, records: u64, unpriced_records: u64 }` — the atomic fact: **one (period × harness × model) cell**, not per turn/message/chat/project.
- `crates/proto/src/usage.rs:51-56` `UsageSessions { harness, sessions: u64 }` — distinct session ids seen in the window.
- Derived view for every consumer: `UsageView` (`:88-97`) with `ProviderTotal`, `ModelTotal`, `PeriodTotal { start, by_provider: Vec<(f64,u64)>, cost, tokens }`, built in `UsageView::new` (`:100-175`), `active()` (`:177-181`), and the formatters `percent/plural/group_thousands/format_tokens/format_usd` (`:184-252`).
- Fixed provider set + windows: `USAGE_PROVIDERS = [Codex, ClaudeCode, Grok]` (`:58-59`), `USAGE_WINDOWS = [1 "Past 24h", 7, 30, 90]` (`:60-65`). The internal record is richer but only these three harnesses feed it.

There is **no** per-message, per-chat or per-project token entity. Chats are only counted as "sessions" (distinct `sessionId`), never attributed to a Zeron chat or project.

### (b) Provider plan / rate-limit usage — "Plan limits"

- `crates/proto/src/entities.rs` … actually `zeron_proto::AgentUsageWindow { label: String, used_fraction: f32, resets_at: Option<DateTime<Utc>> }` (defined in `crates/proto/src/entities.rs` in `../zeron:1544-1548`; same type in reina — see usages `crates/proto/src/account_usage.rs:6`), plus `AgentExtraUsage { enabled, used, limit, currency }` (`crates/proto/src/account_usage.rs:65-94`).
- Per-account live snapshot: `struct UsageSnapshot { windows, plan_label, extra_usage, codex_reset_credits }` — `crates/engine/src/agent_accounts.rs:627-635`.
- Per-account cache entry: `UsageEntry { usage, fetched_at, error, checked_at, retry_at, credentials }` — `crates/engine/src/agent_accounts.rs:749-767`, persisted as `UsageCacheFile { entries: HashMap<String, UsageEntry> }` (`:812-815`), keyed `"{harness}:{accountKey}"` (`:908-909`).
- Presentation model: `UsageBlock` (label, headline "% left", resets, fill, level, pace marker, footers) — `crates/proto/src/account_usage.rs:194-206`, built per window by `window_block` (`:217-253`) and per account by `usage_blocks` (`:272-279`). Thresholds `USAGE_WARN_FRACTION = 0.80`, `USAGE_CRITICAL_FRACTION = 0.95` (`:170-171`), `usage_level` (`:184-192`).
- Pace: `usage_pace` (`:124-168`) → `PaceStatus {Ahead,OnTrack,Behind}`, `expected_remaining`, `"N% in reserve" / "N% in deficit"`, `"Lasts until reset" / "Runs out in …" / "Limit reached"`. Window durations are a hardcoded table: Session 300m, Week 10080m, Day 1440m, Month 43200m (`:113-121`); unknown labels get no pace (`:463`).

### (c) Per-session statistics & cost — the footer chip / hover card

- `crates/proto/src/agent.rs:2704-2731` `SessionStats { turns, steps, llm_ms, tool_ms, ttft_ms, ttft_count, output_tokens, usage_llm_ms, input_tokens, cache_read_tokens, cache_write_tokens, cache_ttl_secs, cache_touched_at, cost_micros, cost_estimated, unpriced_turns, cost_session, cost_session_micros }`. **Cost is stored in micro-USD** (`u64`).
- Cost composition: a harness-reported running total (`AgentEvent::Cost`, Claude only) is turned into a delta by `SessionStats::note_cost` / `bank_cost` (`crates/proto/src/agent.rs:2765-2790`), where `cost_session` is an FNV hash of the harness session id so `--resume`/`--fork-session` continues rather than recounts; `cost_usd()` (`:2792-2794`). Otherwise the engine prices the turn itself: `crates/engine/src/sessions.rs:9103-9127` (`record_session_stats` → `crate::model_prices::estimate`, sets `cost_estimated = true` or `unpriced_turns = turns`).
- Formatting shared by desktop and phone: `crates/proto/src/stats_view.rs` — `chip_label` (`:58`), `stats_rows` (`:105`), `cost_headline` (`:131`, prefixes `≈` for estimates and `≥` for partial), `cost_note` (`:141`), `token_split` (`:158`).

### Price table: fetched, cached, not hardcoded

`crates/engine/src/model_prices.rs`

- Source `https://models.dev/api.json` (`:11`), refreshed at most every 24 h (`:12`), persisted to `{data_dir}/model-prices.json` atomically (`:69-71`, `:145-153`), loaded at engine start (`crates/engine/src/lib.rs:647`).
- Refresh is **privacy-gated on `catalogs`** ("Download model lists and prices"): `model_prices.rs:119-123` plus `crates/engine/src/privacy.rs:13-19`.
- Unit: USD per million tokens (`:14-25`), `per_million` (`:39-44`), `usd` (`:46-48`); `cache_read`/`cache_write` fall back to `input` when absent (`:42-43`).
- Blended price for routing/menus: `(3*input + output)/4` (`:50-52`, `:202-204`).
- Cache savings = `cached_tokens * (input - cache_read) / 1e6` (`:54-56`).
- Model-name lookup: strips `[1m]`-style suffixes, honours `provider/model`, then tries the harness's maker (`claude-code→anthropic`, `codex→openai`, `grok→xai`, `antigravity→google`), then any provider (`:156-180`). Unknown model → `None` → the record is counted in `unpriced_records` (`crates/engine/src/usage.rs:666`).

---

## 2. Data sources per harness

Two independent pipelines.

### 2.1 Transcript files on disk (token/cost) — `crates/engine/src/usage.rs`

Roots: `UsageRoots::new(claude_config_dir, codex_home, grok_home)` (`:25-31`) maps to `~/.claude/projects`, `~/.codex/sessions`, `~/.grok/sessions` (`:33-42`), where those dirs come from `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GROK_HOME` (`crates/engine/src/agent_accounts.rs:239-275`, `crates/engine/src/agent_accounts/stores.rs:82-84`). Any other harness returns early (`usage.rs:37`) — **Pi, Cursor, OpenCode, Antigravity, Devin, Hermes, Muse contribute nothing to token usage.** Extra provider instances with a native home are added at request time (`crates/engine/src/rpc.rs:6152-6167`).

Scan: recursive walk (`:134-171`), `.jsonl` only, except Grok which only takes files named `updates.jsonl` (`:73-81`); files whose mtime is older than the window minus `MTIME_SLACK = 36h` are skipped (`:16`, `:69-70`, `:162`), so late-written lines are still caught. Parsing is parallel (1–8 threads, `:187-209`) with a process-wide cache keyed by path+len+mtime (`:55-62`, `:173-227`). One global scan mutex (`:62`, `:65`).

Per-harness parsing (`Parser::line`, `:345-352`):

| harness | trigger | fields | code |
|---|---|---|---|
| Claude Code | line contains `"usage"` **and** `"assistant"`, `type == "assistant"` | `timestamp`, `requestId`, `sessionId`, `costUSD`, `message.id`, `message.model`, `message.usage` | `:354-410`, struct `:267-286` |
| Claude `iterations[]` | non-`message` entries with a `model` (advisor/secondary models) | same token shape, key = hash(key, index) | `:391-409` |
| Codex | `session_meta` (session id + fork detection), `turn_context` (model), `event_msg`/`token_count.info.last_token_usage` | `input_tokens`, `cached_input_tokens`, `cache_write_input_tokens`, `output_tokens` | `:412-495` |
| Grok | `params.update.sessionUpdate == "turn_completed"` | `usage.modelUsage{model: …}`, `costUsdTicks`, `prompt_id`, `_meta.agentTimestampMs` | `:497-573` |

Token normalisation: `claude_tokens` (`:576-583`, `input/cache_read/cache_creation/output`), `grok_tokens` (`:585-594`, camelCase, subtracts cache from input), `grok_cost` = `costUsdTicks / 1e10` (`:596-602`). Codex subtracts cached+written from input (`:481-489`). Grok also *splits an unticked top-level cost across models pro rata by tokens* (`:559-572`), with `grok_splits_unticked_cost_by_tokens` proving it (`:820-832`).

### 2.2 Provider API probes (plan limits) — `crates/engine/src/agent_accounts.rs` + `agent_accounts/usage.rs`

Every probe goes through `probe_json` (`agent_accounts.rs:5703`) with `HTTP_TIMEOUT = 8s` (`:180`).

| harness | endpoint | parser |
|---|---|---|
| Claude Code | `GET https://api.anthropic.com/api/oauth/usage`, header `anthropic-beta: oauth-2025-04-20` (`:135`, `:4585-4598`) | `claude_usage_windows` → `zeron_proto::plan_usage::claude` (`crates/proto/src/plan_usage.rs:117-170`): `five_hour`/`seven_day` `utilization` 0–100 + `resets_at`, then `limits[] kind=="weekly_scoped"` per model, else legacy `seven_day_{fable,opus,sonnet}` |
| Codex | `GET https://chatgpt.com/backend-api/wham/usage` (`:145`) | `plan_usage::codex` (`:174-200`): `rate_limit.primary_window|secondary_window.used_percent`, label from `limit_window_seconds` via `codex_window_label` (`:219-228`: ≥28d Month, ≥5d Week, else Session), plan from `plan_type` → "ChatGPT Plus" (`:203-212`) |
| Cursor | key → `POST {backend}/auth/exchange_user_api_key`, then `aiserver.v1.DashboardService/GetCurrentPeriodUsage` + `GetSandUsageStatus` (`:150-155`, probe at `:4755-4820`) | `cursor_usage_window` (`:6002-6017`, `planUsage.totalSpend/limit`, `billingCycleEnd`), `cursor_bucket_windows`; windows labelled Cursor / Grok / Other |
| Grok | `GET https://cli-chat-proxy.grok.com/v1/billing?format=credits` + `X-XAI-Token-Auth: xai-grok-cli` (`agent_accounts/usage.rs:34`, `:100-112`) | `grok_usage_snapshot` (`:528-562`): `config.productUsage[product=="GrokBuild"].usagePercent` else `creditUsagePercent`, period type → Day/Week/Month |
| Devin | Connect-JSON `SeatManagementService/GetUserStatus` (`usage.rs:36-39`, `:188-250`) | `devin_usage_snapshot` (`:573-616`) daily/weekly **remaining** percent; also writes identity back into the slot (`:227-249`) |
| Antigravity | `POST /v1internal:loadCodeAssist` then `POST /v1internal:retrieveUserQuotaSummary` with UA `antigravity/acp/zeron` (`usage.rs:42-46`, `:346-379`) | `plan_usage::antigravity` (`:32-111`): per group ("Gemini"/"Claude & GPT"/name) × span (5h→Session, daily, weekly, monthly), plan from `paidTier`/`currentTier` |
| OpenCode/Pi/Hermes (ChatGPT logins) | the Codex endpoint with that login's token (`usage.rs:437-443`, `:465-482`) | `codex_usage_snapshot` |
| OpenCode/Pi `github-copilot`, Hermes pooled | `GET {api}/copilot_internal/user` (`:484-500`) | `copilot_usage_snapshot` (`:653-728`): `quota_snapshots.{premium_interactions,chat,completions}` percent/entitlement, else monthly quotas; plan `copilot_plan` |
| Hermes `nous` | `GET {portal}/api/oauth/account` (`:502-521`) | `nous_usage_snapshot` (`:731-759`): monthly credits |
| Muse | no probe: usage arrives from its own runs (`AgentEvent::PlanUsage`) — `crates/engine/src/agent_accounts/muse.rs:427`, `agent_accounts.rs:4455-4458` | `UsageSnapshot` built from the event |

Token counts during a run come from the harness event stream, not from files:

- Claude: `crates/harness/src/claude/normalize.rs:1975-1995` — `AgentEvent::Cost{ session_id, total_usd }` from the result's `total_cost_usd`, `AgentEvent::Usage` from `usage.input_tokens/output_tokens`, `AgentEvent::PromptCache` from cache_read/creation plus `ttl_secs` (1h vs 5m tier inferred from `cache_creation.ephemeral_*`).
- Codex: `crates/harness/src/codex/normalize.rs:381-414` `UsageTally` diffs successive `tokenUsage.total` and splits cached input out (`:399-403`).
- ACP (Grok/Devin/Hermes/Antigravity): `crates/harness/src/acp/mod.rs:5498-5518` (`usage` or `_meta`), plus `crates/harness/src/acp/system_message.rs:257`.
- Pi: `crates/harness/src/pi/normalize.rs:91-99`, `:257-261`. OpenCode: `crates/harness/src/opencode/mod.rs:3356-3365`. Cursor: `crates/harness/src/cursor/mod.rs:1194` (input/output only).
- Limit events: `crates/harness/src/limit_text.rs` (see §5).

Engine side, per-run accumulation is `crates/engine/src/turn_clock.rs:50-115` (`TurnClock` → `SessionStats`), and live speed is `crates/engine/src/token_rate.rs` (a port of oh-my-pi's `TokenRateMeter`, `:26-28`), exposed as `WatchTokenRate` (`crates/engine/src/sessions.rs:2374-2378`, `crates/engine/src/rpc.rs:5938`).

---

## 3. Storage & persistence

| what | where | retention | synced? |
|---|---|---|---|
| Token/cost usage | **nothing is stored.** Recomputed from `~/.claude/projects`, `~/.codex/sessions`, `~/.grok/sessions` on every `GetUsageSummary` | in-memory `CACHE` (`usage.rs:61`) keyed by path, refreshed when len/mtime change, **never evicted** | no — per device; a caller may target another device (§3.1) |
| Price table | `{data_dir}/model-prices.json`, `{fetched_at, providers}` (`model_prices.rs:61-71`) | 24 h freshness, otherwise reused | no |
| Plan limits | `{data_dir}/agent-accounts/usage-cache.json` (`agent_accounts.rs:346-348`, `:1025-1039`), atomic 0600 write (`:4497-4510`) | entries for forgotten slots pruned on each refresh (`:4487-4493`); `ProbeError::Schema` entries retried at start (`:735-741`) | no (per device); Cloud logins are read by the vault instead (§7) |
| Codex banked resets | inside the account slot/usage cache (`codex_reset_credits`, `agent_accounts.rs:1426`) | — | no |
| Session stats/cost | **the session document** (`crates/doc/src/schema.rs` `session_stats()` / `record_session_stats`), written at turn end (`crates/engine/src/sessions.rs:9103-9127`, `:11366-11373`) | per chat, forever | **yes** — it lives in the Loro doc and rides the existing relay sync (`crates/sync/…`); read back by `GetSessionStats` (`crates/engine/src/rpc.rs:6191-6210`, ≤256 chats) |
| Cloud sandbox metering (not tokens) | per-user DO SQLite: `usage_days` (day × sandbox), `ledger`, `credit_grants` (`edge/src/cloud/metering.ts:12-27`) | closed days immutable; month = operator export | server-side, per user |

No SQLite/Postgres table, no per-device DB, no history file for token usage exists in the app for token usage.

### 3.1 Cross-device

`GetUsageSummary` is in the forwardable set, with the comment "The usage summary reads this device's agent session logs" (`crates/engine/src/rpc.rs:4603`, asserted at `:10780`). So the phone/another desktop asks a *named* device and gets that device's numbers; `apps/zgx/src/claude_panel.rs:168-186` passes `targetDeviceId` through. Nothing merges two devices' token usage into one figure.

---

## 4. IMPORT / backfill / export

**There is no import, no backfill, and no export of usage data.** Explicitly:

- No RPC method, no UI action, no CLI command: the only usage RPCs are `GetUsageSummary` (`crates/rpc/src/lib.rs:215`) and `ListAgentAccounts` (`:614`); `crates/cli/src` contains no usage code at all.
- The Usage settings page's only controls are metric (cost/tokens), window (1/7/30/90), and a Refresh button (`apps/zgx/ui/screens/settings/usage.luau:40-55`, `:317-372`); Plan limits come from the accounts snapshot.
- `rg -i "ccusage|backfill|import_usage|export_usage"` over the whole tree finds nothing usage-related (only CRDT sync backfill and an unrelated launcher comment).
- The one thing resembling an export is the Claude panel writing its summary as a chat note (`apps/zgx/src/claude_panel.rs:205-224` → `WriteChatNote`) and the Cloud operator's month export (`edge/src/cloud/metering.ts:15-22`), neither of which is usage data interchange.

**Dedup, such as it is** (in-memory, per request):

- Claude: `key = hash(message.id, requestId)` when either is present (`usage.rs:374-379`); `Aggregate.seen: HashSet<u64>` skips a record whose key was already counted (`:607`, `:626-630`). This is what stops the same assistant message appearing in a forked session file *and* its parent from being billed twice; the test `claude_content_block_frames_and_advisor_calls_count_once` covers the streaming-frame duplication (`:729-756`).
- Claude iterations: `key = hash(key, index)` (`:399`).
- Codex: identical consecutive `last_token_usage` payloads are ignored (`:470-472`), and a fork's copied history is skipped — `session_meta.forked_from_id` / `source.subagent.thread_spawn.parent_thread_id` sets an anchor, and records within `FORK_COPY_MAX_GAP_MS = 1000` of it are dropped (`:17`, `:441-447`, `:474-480`, test `:758-782`).
- Grok: `key = hash(sessionId, prompt_id, model)` (`:534-536`).
- Codex has **no key at all** (`:494` passes `None`), so the same `token_count` line seen in two files (a fork whose history was copied slower than 1 s) is not deduped.

---

## 5. Aggregation, token rate, quota routing

### Rollups

`summary(roots, days, now)` (`usage.rs:64-92`) → `Aggregate` (`:604-706`):

- Windows: `days == 1` → 24 hourly buckets ending now; else `days` local-midnight buckets, `until` = tomorrow's midnight (`:94-125`, test `:834-848`). `days` clamped to 1..=366 (`:67`) although only 1/7/30/90 are offered.
- Bucket key is `(period, harness, model)` (`:609`, `:640-652`); a record lands in the last period whose start ≤ its timestamp (`:631-635`).
- Cost: harness-reported USD wins, else price table, else `unpriced_records += 1` (`:656-667`); cache savings accumulate on every bucketed record that has a price (`:668-670`).
- Sessions: distinct non-empty session ids per harness (`:671-676`).
- Sorting fixed by `(period, harness_rank, model)` where Codex < Claude < others (`:681-687`, `:708-714`).

Aggregation for display is `UsageView::new` (`crates/proto/src/usage.rs:100-175`) — provider totals, per-period per-provider pairs for the chart lines, model totals sorted by cost desc (`:163`). Three consumers render it: `crates/client/src/host_settings/usage.rs:68-190` (text page), `apps/zgx/src/usage.rs:43-62` (Luau record), `apps/zgx/ui/screens/settings/usage.luau` (bars/chart), plus `apps/zgx/src/claude_panel.rs:180` (Claude `/usage` panel).

### Token rate (live tok/s)

`crates/engine/src/token_rate.rs`: three exponential half-lives 5 s / 20 s / 80 s (`:5`), a hidden-token rate learned from the first billed `Usage` and spread over the segment (`:100-122`), tool/waiting time never ages the sums (`:83-88`, test `:216-251`), and a gate so a thin start shows nothing (`MIN_TOKENS = 200`, `MIN_TIME_MS = 4000`, `:6-7`, `:176-178`). Subagent events are deliberately not counted (`:48-49`, test `:281-299`).

### Quota in routing — yes, it switches accounts/models on remaining quota

`crates/engine/src/routing/quota.rs`

- `CachedQuota` built from an account's windows: worst window = `used_fraction`, reset = latest reset among exhausted windows else earliest (`:14-43`). Staleness `STALE_MS = 15 min` (`:11`); an unknown reset is held `60 min` (`:12`).
- `QuotaBook` merges two sources: the accounts cache (`AgentAccounts::cached_quota`, `crates/engine/src/agent_accounts.rs:1223-1235`) and an in-memory "limit memo" recorded when a run reports a limit (`:99-150`); a probe newer than the memo wins (`merge`, `:51-77`, test `:550-581`). A dev override `ZERON_FAKE_QUOTA=<harness>:<fraction>:<secs>` exists in debug builds only (`:79-96`).
- `gate()` (`:183-277`) runs on every delegated child: if the routed harness is exhausted, it applies the `OutOfQuota` policy — `Native` (hand the task back to the parent, with a message telling the parent to use its own sub-agent, `:250-269`), `NextInList` (first fallback target that still has quota, else wait, `:227-242`), `Wait` (`:216-226`), or `Ask` (returns a `quota_exhausted:` message asking the model to call `ask_user`, `:272-276`). Reset is formatted local-time (`clock`, `:177-181`) and `wait_until` adds `RESET_SLACK_MS` (`:219`).
- Mid-run: `offer()` (`:279-316`) computes the `LimitOffer { to, preselect, act_at }` shown in the composer (`crates/engine/src/sessions.rs:1326`, `:11359-11362`).
- Where the memo comes from: `AgentEvent::UsageLimit` from the harness → `quota.note_limit(...)` (`crates/engine/src/sessions.rs:11322-11327`), cleared on a completed turn (`:11333`); `resume_schedule` then schedules the auto-resume (`:11353-11362`, `crates/engine/src/resume_schedule.rs:235`).
- Detection of "a limit" is a message classifier: `crates/harness/src/limit_text.rs` — 8 phrases (`:3-12`), 429 detection that avoids numbers like `0.429` or port `4290` (`:63-77`), local-disk-quota exclusions (`:13`, `:22-23`), and `done_events` turning a failed turn into `UsageLimit { resets_at }` where a per-minute throttle gets +60 s and a plan limit gets an unknown reset (`:26-31`, `:41-61`, tests `:79-153`). Each harness also detects limits natively: `crates/harness/src/codex/normalize.rs:354`, `:1091-1107`; `crates/harness/src/claude/normalize.rs:925-936` (`rejected_windows`), `:2500`, `:2546`; `crates/harness/src/cursor/mod.rs:1319`; `crates/harness/src/acp/mod.rs:9566`.
- Usage also prices the routing preview: `crates/engine/src/routing/preview.rs:27` takes a `price` fn and `multiplier` (`:48-59`) shows a route's cost multiple vs the base model; wired at `crates/engine/src/rpc.rs:2476`.

---

## 6. UI/UX

1. **Rail ring + hover card** — `apps/zgx/ui/screens/shell/rail_usage.luau`: the tightest window of the *active* account of each usage-reporting provider (`live_accounts` `:40-52`, `most_used` `:54-60`, `tightest` `:62-70`), a ring with the agent's mark (`usage_ring` `:227-341`), red + `!` at a limit (`:325`), a hover card listing each account's windows with bars and "Limit reached" (`:97-225`), and click → Usage page. Mounted at `apps/zgx/ui/screens/shell/rail.luau:578-587`; hidden unless the `usage` builtin is on ("Usage on the rail", `apps/zgx/ui/locales/en.json:3759-3761`, builtin list `apps/zgx/ui/screens/plugins/builtins.luau:14`).
2. **Settings → Usage** — registered at `apps/zgx/ui/screens/settings/init.luau:62`; body `apps/zgx/ui/screens/settings/usage.luau`: headline cost with "API estimate" and "N responses excluded" (`:262-300`), Cost/Tokens segmented control, 1/7/30/90 select, refresh icon button (`:317-372`), per-provider rows with share of cost/tokens and session count (`:145-207`), a bar chart per hour/day with axis + tooltips (`nice_scale` `:69-88`, `bar` `:116-143`), and a breakdown by model / by period.
3. **Settings → Providers cards** — plan meters per account: two windows + reset times, pace footers (`apps/zgx/src/agents.rs:1866-1930` mapping `usageWindows` → card fields; card renders in `apps/zgx/ui/ds/provider_card.luau`), plus Codex banked resets.
4. **Composer limit notice** — `apps/zgx/ui/ds/composer_limit.luau:15-…` (`#composer-limit`), fed by the engine's `LimitOffer` (`crates/proto/src/agent.rs:430-436`) with switch / wait / cancel.
5. **Claude Code panel** — `/usage` or `/cost` runs the CLI command and *also* renders the token summary; `crates/proto/src/app_commands.rs:176`, `crates/client/src/claude_config.rs:86-93` (`claude_stats_summary`, `STATS_DAYS`), `crates/client/src/claude_config.rs:143` (`run_claude_local_command("/usage")`), `apps/zgx/src/claude_panel.rs:168-186`, plus a text parser for the CLI's own output `crates/proto/src/claude_panel.rs:640-670`.
6. **Session footer / hover card** — `crates/proto/src/stats_view.rs` (`chip_label`, `stats_rows`, `cost_headline`, `cost_note`, `token_split`), rendered for mobile at `crates/mobile/src/client_ffi/composer.rs:317-352`; the docs describe "86 turns 1903 steps · 137 tok/s" and "Session cost … marked ≈" (`crates/docs/articles/usage.md:29-35`).
7. **Phone** — provider accounts carry `usage: Vec<UsageWindowInfo>` + `usage_error` (`crates/mobile/src/client_ffi/providers.rs:33-63`); the `/usage` command card is laid out at `crates/mobile/src/layout/command_cards.rs:228-276`, `:449`.
8. **Live speed in the transcript** — `WatchTokenRate` (`crates/engine/src/sessions.rs:2374-2378`).
9. Docs: `crates/docs/articles/usage.md` (whole page: ring, plan limits with pace, token usage windows, cost provenance, "At a limit"), `crates/docs/articles/updates.md:77` (probe cadence: start, every 5 min, after turns), `docs/context-usage.md` (context ring, explicitly *not* billing).

Polling cadence implemented in the app: `DEVICE_USAGE_MIN = 30s` floor, `DEVICE_USAGE_POLL = 5 min`, `TURN_SETTLE = 5s`, `TURN_REFRESH_MIN = 60s`, `RESET_SETTLE = 3s` (`apps/zgx/src/agents.rs:1969-1979`), with `turns_ended` (`:1983-2006`), `next_reset` (`:2008-2017`) and `schedule_device` (`:1245-1273`) driving `ListAgentAccounts{forceUsage, manual}`. The engine honours the privacy switch: `let quiet = !p.manual && !privacy.usage_checks` → `list_quietly()` instead of probing (`crates/engine/src/rpc.rs:9174-9180`; also `crates/engine/src/plugin_agents.rs:45`).

---

## 7. Edge / vault

`edge/vault/src/providers/usage.ts` (133 lines) is the **server-side twin of the engine's probes**, used for Cloud logins whose tokens only the vault holds:

- `fetchUsage(provider, material, fetchFn)` (`:103-133`): Claude `GET https://api.anthropic.com/api/oauth/usage` with `anthropic-beta: oauth-2025-04-20` (`:22`, `:109-116`); Codex `GET https://chatgpt.com/backend-api/wham/usage` with `chatgpt-account-id` (`:23`, `:117-123`); Antigravity two-call `loadCodeAssist` → `retrieveUserQuotaSummary` on `daily-cloudcode-pa.googleapis.com`, merging `paidTier`/`currentTier` into the quota body (`:26-28`, `:67-101`) so the *engine's own* parser can read it; anything else → `unsupported` (`:126-128`).
- `hasUsage` = claude | codex | antigravity (`:36-37`); API keys and GitHub have no usage view.
- Error mapping never touches the credential: 429 → "Rate limited — try again in a minute", 401/403 → "usage isn't available for this login", other non-2xx → HTTP status, non-JSON → its own reason (`:39-52`, and the header comment `:15-17`).
- Plumbing: `Vault.accountUsage()` (`edge/vault/src/vault.ts:376-385`) → `accounts.usage()` (`edge/vault/src/account.ts:636-657`) which refreshes the token with the same grant path, calls `fetchUsage`, and returns `{ body, fetchedAt }`; typed as `VaultUsageView` (`edge/vault/src/api.ts:166-170`, method decl `:586-588`), exposed via `edge/vault/src/index.ts:134-136`.

The engine consumes it in `crates/engine/src/cloud_accounts.rs`: `USAGE_TTL = 5 min` (`:40`), one usage read per subscription login however many cards show it (`:283-306`), parsed by `crate::agent_accounts::usage_windows_from_reply` (i.e. the *same* `plan_usage` code) with a 3-tier fallback — vault body → what a machine's last run reported (`reported_usage`, `:557-575`) → last good windows + reason (`stale`, `:577-585`) — cached in a process map (`:479-500`).

So yes: **the vault performs provider usage API calls server-side**, but does no aggregation, storage, or costing.

---

## 8. Diff vs `./zeron` (the current repo)

### Already present in `./zeron`

| item | status in `./zeron` |
|---|---|
| `crates/proto/src/plan_usage.rs` | present (253 lines vs reina's 301). Diff = reina adds doc comments, drops zeron's `claude_gateway` branch (zeron's `from_reply` tries `claude_gateway` first: `../zeron:15`), and zeron keys `ANTIGRAVITY_PROD_API` off `paidTier.usesGcpTos` (reina removed that and always uses the daily host). ~136 changed lines, mostly comments/logic drift |
| `crates/engine/src/agent_accounts/usage.rs` | present (863 lines vs 779). Diff 276 lines: reina is the older baseline; **zeron has extra** `antigravity_tier_base`/`antigravity_quota_base` prod-host routing, while reina has the fuller module docs. Probe coverage (Grok/Devin/OpenCode/Pi/Hermes/Nous/Copilot/Antigravity) is the same |
| `crates/engine/src/agent_accounts.rs` usage cache | present: `usage-cache.json` (`../zeron:199`), `UsageEntry` (`:505`), `persist_usage` (`:4816`), `retry_format_errors` (`:494`), `usage_error_message` (`:6973`) — reina's version is the same logic with far more comments |
| `crates/engine/src/cloud_accounts.rs` | present, `USAGE_TTL` (`../zeron:19`), `CachedUsage` (`:451`), `usage()` (`:475`) — 155 changed lines, mostly comments + reina dropping `RENAME_AGENT_ACCOUNT` |
| `edge/vault/src/providers/usage.ts` | present (166 lines vs 133). **zeron has more**: `anthropic-key` supported in `hasUsage`, `gatewayUsage` for a Claude gateway base URL, and the GCP-ToS prod host routing (`../zeron` diff at the `hasUsage`/`antigravityUsage`/`gatewayUsage` hunks) |
| `AgentUsageWindow`, `AgentAccount.usage_windows`, `AgentEvent::PlanUsage`, `AgentEvent::Usage` | present (`../zeron/crates/proto/src/entities.rs:1544-1548`, `agent.rs:1029-1037`) |
| Plan-limit rendering (provider cards, mobile accounts) | present (`../zeron/apps/zgx/ui/ds/provider_card.luau`, 1498 lines vs reina's 1733) |
| Cloud sandbox metering (`edge/src/cloud/metering.ts`, `billing.ts`) | present in both (differing versions) |
| `docs/context-usage.md` | present, effectively identical (38 lines each) |

### Missing from `./zeron` (all of these are reina-only)

- `crates/engine/src/usage.rs` (849) — transcript aggregation, the whole token/cost pipeline
- `crates/engine/src/model_prices.rs` (276) — models.dev price table, caching, privacy gate
- `crates/engine/src/token_rate.rs` (300) — live tok/s meter
- `crates/engine/src/routing/quota.rs` (638) and `routing/preview.rs`, `routing/mod.rs`, `routing/guidance.rs` — no `zeron/crates/engine/src/routing*` at all, no `QuotaState`/`OutOfQuota`/`RoutingSettings`, no `resume_schedule.rs`
- `crates/proto/src/usage.rs` (252), `crates/proto/src/account_usage.rs` (530), `crates/proto/src/stats_view.rs` (535), `crates/proto/src/routing.rs`, `route_preview.rs`
- `SessionStats` entirely (`crates/proto/src/agent.rs:2704`), `AgentEvent::Cost`, `AgentEvent::UsageLimit`, `LimitOffer`/`LimitsResume`, `crates/engine/src/turn_clock.rs`
- `crates/harness/src/limit_text.rs` (154); zeron detects limits only inside each adapter (`../zeron/crates/harness/src/codex/normalize.rs:402`) and has no generic classifier/`UsageLimit` event
- `GetUsageSummary` RPC (`crates/rpc/src/lib.rs:215`) and its handler (`crates/engine/src/rpc.rs:6144-6174`)
- `crates/client/src/host_settings/usage.rs`, `apps/zgx/src/usage.rs`, `apps/zgx/ui/account/usage.luau`, `apps/zgx/ui/screens/settings/usage.luau`, `apps/zgx/ui/screens/shell/rail_usage.luau`, `apps/zgx/ui/ds/composer_limit.luau`, `apps/zgx/ui/tests/usage*`
- `crates/docs/articles/usage.md` (and zeron has no `crates/docs/articles` directory at all)
- `cached_quota()` on `AgentAccounts` (the quota book's data source) — not in `../zeron`

Net: `./zeron` has **plan-limit usage (device + Cloud vault)**, reina-zeron adds **token/cost usage, per-session stats/cost, live token rate, the limit classifier, and quota-aware routing**.

---

## 9. Quality assessment

### Strengths

1. **No new storage for token usage.** Reading the agents' own transcripts means zero migration, no double bookkeeping, and numbers that match `ccusage`/the providers by construction. Cost provenance is explicit and honest: harness-reported vs priced (`usage.rs:656-667`), `≈` for estimates and `≥` for partials (`stats_view.rs:131-139`), "excludes N responses on models with no known price" (`host_settings/usage.rs:102-107`).
2. **Correct dedup thinking** for the hard cases: Claude streaming frames + advisor iterations, Codex fork copies, Grok per-model splits (`usage.rs:374-409`, `:441-480`, `:559-572`) — each with a test.
3. **Plan-usage cache is stale-while-revalidate with real backoff semantics**: last good windows survive failures, `Retry-After` honoured, only 401/403 counts as a rejected token, single-flight refresh, a credential fingerprint so a re-login retries immediately (`agent_accounts.rs:639-810`, `:4442-4520`). This is the most reusable part of the whole feature.
4. **Pace/projection is pure and localised** (`account_usage.rs:124-168`) — trivially portable and testable, and it makes the meters actionable rather than decorative.
5. **Quota routing is a genuinely different capability**, not a dashboard: a delegated child moves off an exhausted agent, or the parent is told to run natively, with `Ask` as a safe default for ambiguity (`quota.rs:183-277`), and the routing preview shows a price multiplier so the choice is cost-aware (`preview.rs:48-59`).
6. **One formatting layer per platform** (`proto/usage.rs`, `proto/account_usage.rs`, `proto/stats_view.rs`) so desktop, Luau and mobile can't disagree — the Luau even replicates the chart scale (`settings/usage.luau:69-88`).
7. Privacy switches are respected at the source (`privacy.rs:13-19`, `model_prices.rs:119-123`, `rpc.rs:9174-9180`).

### Weaknesses / avoid

1. **`CACHE` is an unbounded in-memory map** (`usage.rs:61`, inserted at `:210-224`, never removed, no LRU). A long-lived engine with many transcripts grows monotonically; each entry holds every record of the file.
2. **Dedup is per-request and 64-bit-hash based** (`usage.rs:261-265`, `:607`). Collisions silently drop revenue; and because `seen` is global across harnesses and files, correctness depends on the id namespaces never overlapping. Codex has no key at all (`:494`), so its dedup rests on "identical consecutive payload" plus a 1-second fork window — brittle if a fork's copy is written slower.
3. **36 h mtime slack + no persisted index** means re-reading whole files often; `SCAN` serialises all callers, and a 90-day window over years of transcripts is O(all bytes) on a cold cache.
4. **Only three harnesses, only their default homes.** Pi, OpenCode, Cursor, Antigravity, Devin, Hermes, Muse (all supported agents) contribute zero token/cost data, and there is no config to point at another log dir beyond provider instances (`rpc.rs:6152-6167`). The `USAGE_PROVIDERS` constant (`proto/usage.rs:58`) hardcodes it.
5. **No attribution beyond (day, harness, model).** No chat, no project, no workspace — so "what did this project cost" cannot be answered, and `UsageView` is the only rollup (no arbitrary-range or group-by).
6. **Two numbers for the same spend**: the Usage page (recomputed from logs, USD floats) and session stats (doc-persisted, micro-USD). They will disagree (retention window, forks, unpriced models) and nothing reconciles them.
7. **The price table is a single external dependency** (models.dev) with no pinned fallback: offline first run (or `catalogs` off, or no prior cache) prices nothing, so the page can legitimately read "$0.00 / N unpriced". `Price` also ignores discount tiers/batch pricing/`service_tier`.
8. **Reported-cost paths are harness-specific and undocumented in one place**: `costUSD` per Claude line (`usage.rs:276`, `:382`), Grok `costUsdTicks/1e10` (`:596-602`) with heuristic pro-rata splitting, Codex with no cost at all. A schema change in any of them silently degrades to token estimates.
9. **The limit classifier is English-only substring matching** (`limit_text.rs:3-31`) — it will miss localized/reworded provider errors, and the negative list had to grow to avoid "disk quota" and `4290` false positives (`:13`, `:63-77`). It's the cheapest thing to port *and* the thing that will need the most maintenance.
10. **`agent_accounts.rs` is 9 012 lines** and owns detection, OAuth, refresh, 10 probes, cache, and error copy; the usage probe for each provider is welded to slot/keychain specifics (`claude_usage` `:4540`, cursor key exchange `:4755`). Porting "usage probes" is really porting that file.
11. **No import/export at all** (see §4) — which is exactly the gap the new feature is meant to close, and there is no id/versioning sketch to build on: nothing in the repo can consume a historical dump, and `UsageSummary` is a *rendered* shape (`periods: Vec<i64>` positions, not dates), so it is a poor interchange format.
12. Small nits: `USAGE_PROVIDERS`/`harness_rank` bias ordering toward Codex (`usage.rs:708-714`); `days` accepts 1..366 internally while UI offers 4 values (`:67`); a leftover mention of the removed gpui app ("the shipping app's Usage page (crates/ui usage.rs)", `apps/zgx/ui/screens/settings/usage.luau:2`) and `zeron/crates/ui` no longer exists in either repo.

---

## Portable pieces

Sizes are non-test LOC from the counts above. "Coupling" = how much of the engine's core you must also take.

| Piece | File | ~LOC | Coupling | Verdict |
|---|---|---|---|---|
| Usage DTOs + formatters | `crates/proto/src/usage.rs` | 252 | none (only `HarnessId`) | **Port as-is** |
| Plan-meter model: pace, blocks, thresholds, extra usage | `crates/proto/src/account_usage.rs` | 385 (+145 tests) | none (proto entities) | **Port as-is** — best value/effort |
| Reply parsers (Claude/Codex/Antigravity) | `crates/proto/src/plan_usage.rs` | 241 | none | **Port, then re-merge zeron's `claude_gateway` + GCP-ToS host logic** |
| Session stats/footer formatting | `crates/proto/src/stats_view.rs` | 298 | needs `SessionStats` (proto) | Port with the stats work |
| `SessionStats` + `note_cost`/`bank_cost` | `crates/proto/src/agent.rs:2704-2810` | ~110 | doc schema, turn clock | Port; touches the doc (sync) |
| Turn accumulator | `crates/engine/src/turn_clock.rs` | 154 | `AgentEvent` only | Port |
| Live token-rate meter | `crates/engine/src/token_rate.rs` | 181 | `AgentEvent` + `transcript::CHARS_PER_TOKEN` | **Port as-is** |
| Limit classifier | `crates/harness/src/limit_text.rs` | 79 | `AgentEvent`/`DoneStatus` | **Port as-is** (expect maintenance) |
| Transcript scanner + per-harness JSONL parsers | `crates/engine/src/usage.rs` | 716 | filesystem, 3 harness log formats, `model_prices`, thread pool, global cache | Port; **rewrite the cache + dedup** before shipping |
| Price table | `crates/engine/src/model_prices.rs` | 206 | `reqwest`+`tokio`, `privacy::catalogs`, `SessionStats` | Port; add a pinned seed table |
| Plan-usage probe cache (stale-while-revalidate + backoff + fingerprint) | `crates/engine/src/agent_accounts.rs:639-810`, `:4442-4520` | ~250 | needs `Slot`/`ProbeError`/`AgentAccounts` internals | Port the *policy*; the probes are welded to accounts |
| Per-provider probe parsers | `crates/engine/src/agent_accounts/usage.rs` | 779 | request plumbing, stores, keychain | Mostly already in `./zeron`; diff and merge |
| Cloud vault usage fetch | `edge/vault/src/providers/usage.ts` | 133 | already in `./zeron` (richer) | **Nothing to port**; verify zeron's copy wins |
| Usage page adapter (Luau bridge) | `apps/zgx/src/usage.rs` | 100 | `UsageView` | Port |
| Usage page UI | `apps/zgx/ui/screens/settings/usage.luau` | 536 | `@account/usage`, `ds` | Port/redesign |
| Rail ring + hover card | `apps/zgx/ui/screens/shell/rail_usage.luau` | 345 | `agents.on_device`, `ds` | Port/redesign |
| Composer limit notice | `apps/zgx/ui/ds/composer_limit.luau` | 114 | `LimitOffer` | Port with routing |
| Text page (only if a TUI/text host exists) | `crates/client/src/host_settings/usage.rs` | 192 | `crates/client` `Page` model | Skip unless needed |
| Quota gate + preview | `crates/engine/src/routing/quota.rs` (+ `preview.rs`, `resume_schedule.rs`) | 318 (+~250) | **high**: routing settings, `AgentAccounts::cached_quota`, delegation, `RESET_SLACK_MS`, doc "wait" state | Port only if you also take routing/delegation — otherwise borrow `CachedQuota`/`merge` alone (~90 LOC, no coupling) |

Rough totals: **~1 850 proto+pure LOC** (usage, account_usage, plan_usage, stats_view, limit_text, token_rate) with essentially no engine coupling — that is the part I would lift first, and it is also where the import feature will need new types (`UsageRecord` with a stable id + timestamps), since today's `UsageSummary` is a rendered, position-indexed shape with no ids (`crates/proto/src/usage.rs:5-14`).