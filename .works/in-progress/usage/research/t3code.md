# Khảo sát: usage trong t3code

> Báo cáo khảo sát gốc, do chat con Pi `deepseek/deepseek-flash` viết ngày 09/12/2026, chỉ đọc code. [← README](../README.md)
> Các kết luận then chốt đã được kiểm lại bằng tay. Số dòng là tại thời điểm khảo sát và có thể đã lệch: tìm theo tên symbol.

# t3code Usage Feature — Deep Dive

Repo: `./t3code` @ `7fe33cc483`. All paths below are relative to `t3code/`. Every claim carries `file:line`.

---

## 0. One-paragraph mental model

t3code's "usage" is **not** a usage database populated by the agent at run time. It is a **retroactive log scanner**: for each enabled+consented provider instance it resolves one or more local directories (`~/.claude/projects`, `~/.codex/sessions`, `~/.grok/sessions`, OpenCode/Antigravity SQLite, Muse `session.jsonl`, Pi sessions) or an account-level HTTP API (Cursor), parses token records into a normalized `UsageRecord`, prices them against a fetched LiteLLM rate table, buckets them by day/hour × provider × model × source, and ships a `UsageSummary` to clients, where a `mergeUsage` reducer folds N environments' summaries into one view. **Limits** are a separate pipeline entirely: provider probes (5-minute loop) plus in-stream events, deduped/pooled client-side by account. There is **no import/export UI** — the log scan *is* the import, and the only "export" is the per-environment `UsageSummary` RPC.

---

## 1. Data model / contracts

### 1.1 Token usage (`packages/contracts/src/usage.ts`)

- `USAGE_CONTRACT_VERSION = 6`, `USAGE_MERGE_COMPATIBLE_SINCE = 4` — versions outside `[4, 6]` are refused rather than misread (`usage.ts:8-10`, `shared/src/usageMerge.ts:298-300`).
- `UsageProviderKind = "claude" | "codex" | "grok" | "cursor" | "opencode" | "antigravity" | "pi" | "muse"` (`usage.ts:12-21`) — a closed set, unlike provider driver kinds.
- `UsageDay` is a branded `YYYY-MM-DD` string, not a timestamp (`usage.ts:23-27`); `UsageResolution = "day" | "hour"` (`usage.ts:29`).
- `UsageCostSource = "providerReported" | "modelPriced" | "unpriced"` (`usage.ts:31`) — cost provenance is a first-class field.
- Token units (`usage.ts:33-42`), with the invariant documented inline: *"Sum uncached input, cache reads, and cache writes for input totals; reasoning is already included in output."* `reasoningTokens` is a **subset** of `outputTokens` and must never be added (`provider-core/src/server/usage.ts:39-47`).
- `UsageBucket` (`usage.ts:48-72`) is the wire unit: `{ day, hourStart?, provider, model, sourcePath?, totals, costUsd, cacheSavingsUsd, categoryCostUsd?{input,cacheRead,cacheWrite,output}, fastCostUsd?, ultrafastCostUsd?, speedPremiumUsd?, costSource, records, unpricedRecords, unpricedTokens?, sessions }`.
- Source identity (`usage.ts:74-86`): `{ hostId, provider, resolvedHomePath, volumeId, physicalSourceId? }` — `volumeId` is `dev:inode` so two machines with identical hostname+home don't collapse; `physicalSourceId` bridges a Windows-native server and a WSL server reading the same directory (`usage.ts:76-82`).
- `UsageSource` (`usage.ts:91-103`): `status: "ok"|"missing"|"partial"|"failed"`, `scannedFiles`, `skippedFiles`, `malformedRecords`, `distinctSessions` (documented as the correct thing to total, since buckets double-count sessions spanning days/models — `usage.ts:96`), `message`, `refreshing?`.
- `UsagePricing` (`usage.ts:105-112`): `{ status: fresh|cached|unavailable, source, fetchedAt, knownModels }` — the UI tells users where the numbers come from.
- `UsageSummaryInput` (`usage.ts:132-145`): `sinceDay`, `untilDay`, **IANA `timeZone`** (offsets are rejected because they fail across DST — `usage.ts:135`), optional `resolution`, `sinceTime`/`untilTime` (hourly mode), `awaitRefresh`, `provisional`, `modelFilter`.
- `UsageSummary` (`usage.ts:159-180`): `contractVersion`, `readAt`, `timeZone`, `sinceDay/untilDay`, `buckets`, `sources`, `pricing`, `scanDurationMs`, echoed `modelFilter?`, `accessRequests?`.
- `UsageAccessRequest` (`usage.ts:147-157`): `{ instanceId, driver, provider, paths }` — returned when a provider is enabled but the user has not consented; *nothing was read* (`usage.ts:146` comment).
- `UsageReadError` has exactly two reasons: `scanFailed` / `invalidWindow` (`usage.ts:182-187`).
- Internal normalized record (`packages/provider-core/src/server/usage.ts:14-29`): `{ provider, timestampMs, model, rateModel?, sessionId, totals, cacheCreation1hTokens?, reportedCostUsd: number|null, speed: "standard"|"fast"|"ultrafast", modelCalls?, unresolvedServiceTierTurnId?, dedupeKey: string|null }`. `dedupeKey === null` means "this event is unique by construction, count it as-is".

### 1.2 Limits (`packages/contracts/src/providerUsageLimits.ts`)

- `ServerProviderUsageWindow` (`:12-23`): `{ id, kind: "session"|"weekly"|"monthly"|"other", label, modelIds?, providerIds?, usedPercent: 0..100, resetsAt?: ISO, windowDurationMins? }`. **Stable per-provider `id`** so sparse updates can merge into a full probe (`:11`).
- `ServerProviderUsageLimits` (`:46-69`): `{ checkedAt, windows, zeroSpendCap?, credentialFingerprint?, resetCredits?, externalUsage?{label,url}, needsUsageAccess?, unavailable?{reason: "unsupported"|"probeFailed", message?} }`. `zeroSpendCap` exists because a $0 monthly cap has no percentage and therefore cannot be a window (`:54`).
- Reset credits (`:26-43`): `availableCount`, `nextExpiresAt`, `nextCreditId` (pins hub redemption across clients/retries), and `options[]` when resets differ in what they refill.
- `ProviderUsageLimitsUpdate` (`:72-75`) — only `windows`; merged by `id`, omitted windows stay unchanged.
- External source ids: `UsageLimitSourceId` is a branded string in its own module to avoid an import cycle between settings and limit contracts (`packages/contracts/src/usageLimitSourceId.ts:3-5`).
- `UsageLimitSourceSnapshot` (`:109-125`): `kind: "cliproxy"|"http"`, `origin`, `endpoint`, `checkedAt`, `accounts[]`, `quotaAccounts?`, `unreadProviders?`, `error?`.
- HTTP quota contract is 1.0 (`:87-107`): `{ version: 1, accounts: [{ id, label, providerInstanceId?, windows: [{id,kind,label,usedPercent,resetsAt?}] }] }` — the same shape documented at `docs/user/usage.md` §"Connect an HTTP quota source".
- `UsageLimitsReport` (`:166-188`) is the per-account flattened view used by `/usage-limits`.

**Units summary.** Tokens: integers, `Math.trunc`, ≤0 → 0 (`provider-core/src/server/usage.ts:49-51`). Money: USD floats, rounded to 1e-6 per bucket (`apps/server/src/usage/usageAggregation.ts:486-488`). Limits: percent 0–100 on the wire; streamed utilizations are 0–1 and multiplied by 100 at the edge (`apps/server/src/provider/claudeUsageLimits.ts:175`).

---

## 2. Per-provider data sources

Shared vocabulary first: a provider reader is either `kind: "transcripts"` (directories + a line format) or `kind: "scan"` (provider returns ready-made scan blobs) — `packages/provider-core/src/server/usage.ts:117-147`. Built-ins are discovered from driver metadata: `BUILT_IN_USAGE_DRIVERS.flatMap(d => d.usage)` (`apps/server/src/usage/UsageService.ts:80-96`).

File walking/reading is centralized: `listTranscriptFiles` recurses for `*.jsonl` / `*.jsonl.zst` with a single-file-name override, prefilters by `mtime >= sinceMs`, and reports unreadable paths instead of throwing (`apps/server/src/usage/usageTranscriptReader.ts:88-147`).

### Claude (`claudeAgent`)
- **Usage.** Directories: `settings.homePath` → `$CLAUDE_CONFIG_DIR` → `~/.claude`, then `<home>/projects` (`apps/server/src/provider/Drivers/claudeUsage.ts:135-149`); i.e. `~/.claude/projects/**/*.jsonl`.
- Parser (`claudeUsage.ts:40-119`): only `type === "assistant"`; requires `message.usage`, a parseable top-level `timestamp`, and a non-empty `message.model` that isn't `<synthetic>` (`:44-58`, `:16`).
- Field mapping (`:72-83`): `input_tokens`→uncached, `cache_read_input_tokens`→cached, `cache_creation_input_tokens`→cache write, `output_tokens`→output, `reasoningTokens` hard-coded `0` ("Anthropic folds thinking tokens into output", `:77-78`).
- 1h cache split from `cache_creation.ephemeral_1h_input_tokens` (`:33-38`), stored only when > 0; the 5-minute remainder is implied and matters only for pricing.
- `reportedCostUsd` from a **top-level `costUSD`** if the client wrote one (`:65`, `:81`); `speed: "fast"` when `usage.speed === "fast"` (`:82`).
- **Advisor calls are separate records**: each `message.usage.iterations[].type === "advisor_message"` becomes its own `UsageRecord` on the advisor's model with dedupe key `...:advisor:<index>` (`:86-117`).
- Dedup key = `` `${message.id}:${requestId}` `` (`:60-63`) with an explicit note that Claude repeats the key per content block and subagent blocks progress from stream-start to final usage, so copies must be **merged by per-channel max, not summed** (`:18-22`).
- Stream projection: `selectFields` keeps only `type, timestamp, requestId, sessionId, costUSD, message.{id,model,usage}`; `usageMarkers: ['"usage"']` is a raw-substring prefilter (`:121-133`).
- **Limits.** Two paths, both gated on usage access:
  1. *Probe.* The capabilities probe opens a Claude Agent SDK query and calls `q.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET({ skipBehaviors: true })` with its own timeout (`apps/server/src/provider/ClaudeProvider.ts:553-586`). Mapping (`apps/server/src/provider/claudeUsageLimits.ts:187-240`): `five_hour`→`session`/`Session`/300min, `seven_day`→`weekly`/`Weekly`/10080min (`:22-27`), `rate_limits.model_scoped[]`→`seven_day_<token>` weekly rows labelled `Weekly · <display_name>` (`:50-79`, `:205-212`), `spend`/`extra_usage`→`monthly_spend` (`:30`, `:96-117`, `:213-221`), and `zeroSpendCap` when a spend limit of 0 is enabled (`:223-227`). `rate_limits_available === false` ⇒ `unsupported`, otherwise missing body ⇒ `probeFailed` (`:192-200`).
  2. *Stream.* `rate_limit_event` frames become sparse window updates during a turn: `claudeRateLimitEventToUpdate` (`claudeUsageLimits.ts:167-184`) invoked from the adapter (`apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts:11662-11676`), publishing through `onUsageLimits` and also driving the in-turn "you're blocked" path (`ClaudeAdapterV2.ts:11678-11695`).
- **Reset credits.** `GET https://api.anthropic.com/api/oauth/usage?cedar_ember=1&skip_spend=1` with `Authorization: Bearer <accessToken>`, `anthropic-beta: oauth-2025-04-20`, `user-agent: claude-cli/<version>`; token read from `<configDir>/.credentials.json` → `claudeAiOauth.accessToken`, and **skipped entirely on darwin** (Keychain) (`apps/server/src/provider/claudeResetCredits.ts:194-233`, `:25-30`).
- **Exclusions.** T3's own text-generation runs pass `--no-session-persistence` (`apps/server/src/textGeneration/ClaudeTextGeneration.ts:80`), so titles/commits/PR text never hit transcripts and never get billed.
- **Consent.** The org id, reset credits and every limits read are wrapped in `usageAccess` (`apps/server/src/provider/Drivers/ClaudeDriver.ts:225-232`, `:290-320`, `:388`).

### Codex
- **Usage.** `<sharedHome>/sessions` with `CODEX_HOME` honoured only for non-managed setups without an explicit `homePath` (`apps/server/src/provider/Drivers/codexUsage.ts:546-559`); i.e. `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`.
- Line types (`codexUsage.ts:274-480`): `session_meta` (session id, provider, fork detection), `turn_context` (carries `model`, resets the request-ledger mode), `token_usage_record` (per-request ledger with `response_id`), `thread_settings_applied` (carries `service_tier` → speed), `token_count` (the main path).
- `token_count` carries **neither model nor tier**, so both are carried forward (`codexUsage.ts:140-143`).
- Totals: `input_tokens` is inclusive of cached, so `uncachedInput = input - cached - cache_write`; `reasoning_output_tokens` surfaced separately but inside output (`codexUsage.ts:466-490`). Invariants reject bad rows (`:18-38`).
- Dedup: `dedupeKey = JSON.stringify(["codex", sessionId, responseId])` for ledger rows (`:325`); legacy snapshot rows get `null` (`:487`) and rely on cumulative-counter reconciliation. `sharedSessionsAcrossFiles: true` because a moved rollout leaves a copy (`:517`).
- Heavy correctness logic worth knowing exists: fork-copy suppression with a 1s burst window (`:196-232`), `requestLedgerActive` (identified requests are authoritative over context snapshots, `:333-345`), cumulative rewind/restart/replay detection (`:395-470`), and a resumable `CodexScanState` persisted through the scan cache (`:145-186`).
- **Limits.** *Not* from local JSONL: live quota comes over the app-server JSON-RPC channel (`account/rateLimits/read`) and mapped by `codexRateLimitsToLimits` (`apps/server/src/provider/codexUsageLimits.ts:116-134`). `primary`/`secondary` are positions, not periods: kind is derived from `windowDurationMins` with 5h/weekly fallbacks, and Free/Go plans fall back to monthly (`:39-57`, `:59-98`). `individualLimit` becomes a `monthly` "Monthly credit limit" using `100 - remainingPercent` (`:86-96`). Sparse stream updates are diffed by id to avoid no-op snapshots (`:136-153`). Reset credits from the RPC summary (`:100-114`).
- **Exclusions.** Text generation launches Codex with `--ephemeral` (`apps/server/src/textGeneration/CodexTextGeneration.ts:325`).

### Cursor
- **Usage.** No local logs: the *whole account* is read over Cursor's dashboard API. `POST {endpoint}/aiserver.v1.DashboardService/GetFilteredUsageEvents` with `Authorization: Bearer <accessToken>` from `CURSOR_AUTH_TOKEN` or an exchanged `CURSOR_API_KEY`, `connect-protocol-version: 1`, body `{page, pageSize, startDate, endDate, teamId?, userId?}` (`packages/provider-cursor/src/server/accountUsage.ts:194-215`, `:78-85`). Session identity comes from the JWT `sub` hashed (`:137-160`), teams/personal scopes both read (`:180-190`, `:405-420`).
- Page size 1000, up to 6 pages in flight, boundary overlap reconciled with a KMP-style suffix match and an occurrence index in the dedupe key (`accountUsage.ts:284-300`, `:373-393`). Events map `tokenUsage.{inputTokens,outputTokens,cacheReadTokens,cacheWriteTokens,totalCents}` → totals with `reportedCostUsd = totalCents/100` (`:300-345`). `cursorRateModel` strips `cursor-`/effort/`-fast` suffixes and prefixes `xai/` for grok models (`:33-39`).
- Results are cached to a state-dir file with a TTL, and reads are span-narrowed after failures (`packages/provider-cursor/src/server/CursorUsageAccounts.ts:82-143`).
- **Limits.** `POST {endpoint}/aiserver.v1.DashboardService/GetCurrentPeriodUsage` with the same bearer + `connect-protocol-version: 1` and `x-cursor-client-type: cli` (`packages/provider-cursor/src/server/usageLimits.ts:89-99`). Windows: `totalPercentUsed`, `autoPercentUsed`, `apiPercentUsed` — all `kind: "monthly"`, labels from `CURSOR_USAGE_WINDOWS` (`usageLimits.ts:18-63`, `shared/src/usageLimits.ts:119-136`); `resetsAt` from `billingCycleEnd`, `windowDurationMins` from the cycle span. No percentages ⇒ `unsupported` (`:60-62`).

### Grok
- **Usage.** `~/.grok/sessions/**/updates.jsonl` only — `fileName` restricts the walk because `chat_history`/`events` are huge (`packages/provider-grok/src/server/usage.ts:213-222`).
- Only `params.update.sessionUpdate === "turn_completed"` lines with `update.usage` (`:87-94`). Timestamp prefers `params._meta.agentTimestampMs`, else `timestamp` in s or ms (`:100-114`).
- Per-model `usage.modelUsage{model: totals}` is expanded into one record per model; `costUsdTicks` are fixed-point dollars at 1e10 ticks/USD (`:17-22`), and unticked models split the residual top-level cost by token share (`:148-191`).
- Dedup key includes timestamp because prompt ids restart per process: `${sessionId}:${promptId}:${timestampMs}:${model}` (`:97-98`, `:143`, `:188-189`).
- **Limits.** `GET https://cli-chat-proxy.grok.com/v1/billing?format=credits` with the bearer key from `~/.grok/auth.json` (`GROK_HOME` override), entry `https://auth.x.ai::b1a00492-…` or `https://accounts.x.ai/sign-in` (`packages/provider-grok/src/server/usageLimits.ts:27-41`, `:95-159`). One `subscription` window whose `kind` comes from `currentPeriod.type` (`USAGE_PERIOD_TYPE_WEEKLY|MONTHLY`), `resetsAt` from `period.end`, `windowDurationMins` from start→end (`:65-93`). Returns `unsupported` when `XAI_API_KEY` or a non-default auth deployment is in play (`:98-118`, `:156-158`), and a specific privacy-mode message on 403 (`:184-194`).

### OpenCode
- **Usage.** Reads OpenCode's SQLite DBs `opencode*.db` in `$OPENCODE_DATA_DIR` (comma list) or `$XDG_DATA_HOME/opencode` or `~/.local/share/opencode` (`packages/provider-opencode/src/server/usage.ts:460-498`), plus the legacy `storage/message/**/*.json` tree (`:381-455`).
- Tables `message` / `session_message`, restricted to `type IN ('assistant','compaction')` and JSON-filtered in SQLite to bound I/O; rows paged 64 at a time, projected columns only (`usage.ts:222-350`).
- Fields: `tokens.input/output/reasoning`, `tokens.cache.{read,write}`, `cost`, `model.{id,modelID,providerID}`, `time.created` (`:53-100`). OpenCode's `cost == 0` is ambiguous (free model vs unknown price), so 0 is only trusted as "reported" for `-free` models on its own gateways (`:88-96`).
- Fork/compaction dedupe resolves a copied message to `(parent session, seq)` via `session_v2.fork_boundary` (`:225-300`); dedupe key `opencode:<messageId>` (`:78`).
- **Limits.** Go allowances: `GET https://opencode.ai/zen/go/v1/usage` with a Go key from `auth.json["opencode-go"]`, `$OPENCODE_API_KEY`, or the OpenCode 2 `credential` table (`packages/provider-opencode/src/server/usageLimits.ts:107-142`, `:55-84`). Windows `go_rolling` (session, 300min), `go_weekly`, `go_monthly`, plus a SHA-256 `credentialFingerprint` (`:146-190`). OpenCode 2 adds Console budgets: `GET /api/experimental/usage/limits` → `go.{rolling,weekly,monthly}` meters + `budgets[]` (`packages/provider-opencode/src/server/v2/usageLimits.ts:28-70`, `:72-79`).

### Muse
- **Usage.** Muse's home is discovered by spawning the `muse` binary in readOnly SDK mode (`packages/provider-muse/src/server/MuseUsageHome.ts:26-84`), then scanning `<museHome>/sessions/**/session.jsonl` (`packages/provider-muse/src/server/usage.ts:125-148`). While discovery is pending the reader returns `[{ dir: binaryPath, refreshing: true }]` (`:144`) — the "refreshing" escape hatch in the contract.
- Records are `runtime.session` envelopes with `event.kind ∈ {model_completed, automated_review_completed}`; cache counters are subsets of input and reasoning a subset of output (`usage.ts:21-92`). Dedupe uses `source_run_record_id ?? id` because runtime envelopes get copied into other sessions (`:86-89`).
- **Limits.** From the live adapter's subscription-usage event, converted by `museUsageToLimits` into `session` + `weekly` windows with the tier as plan (`packages/provider-muse/src/server/adapter.ts:1406-1408`, `usageLimits.ts:10-34`). Not persisted across restarts — matches `docs/user/usage.md:41`.

### Pi
- **Usage.** `$PI_CODING_AGENT_SESSION_DIR`, else `$PI_CODING_AGENT_DIR/sessions`, else `~/.pi/agent/sessions`, **plus** any `--session-dir` from the instance launch args (`packages/provider-pi/src/server/usage.ts:128-186`).
- Line types: `session` (carries the session id into parser state), `message` (assistant incl. `responseModel`), `usage`, `compaction`, `branch_summary` (`usage.ts:19-51`). Model is `<provider>/<rateModel>`; `rateModel` strips the provider prefix (`:73`, `:133`). Pi's input/cache counters are already disjoint (`:77-82`). `cost.total > 0` becomes `reportedCostUsd` (`:83-86`). Dedup key includes timestamp+model because Pi fork ids are short random strings (`:98-99`).
- **Limits.** None: the Pi driver registers no limits provider, so its row is simply absent rather than `unsupported`.

### Antigravity
- **Usage.** Walks `$ANTIGRAVITY_DATA_DIR` or defaults `~/.gemini/antigravity{,-cli,-ide,-backup}` and `~/.config/antigravity`, reading every `*.db` (`apps/server/src/provider/Drivers/AntigravityUsage.ts:43-65`, `antigravityUsageReader.ts:538-580`).
- These are conversation stores (`gen_metadata`, `steps`, `trajectory_metadata_blob`) whose blobs are hand-decoded protobuf (`antigravityUsageReader.ts:19-75`, `:260-345`). Model names are learned from metadata with an offline ID table as fallback (`:81-150`), and effort/routing variants map to a base rate model (`:152-...`).
- Cross-file duplicates are reconciled with a union-find over candidate keys, merging per-channel maxima and picking the best model/timestamp quality (`:420-500`).
- **Limits.** None.

---

## 3. Merging

Three distinct merges exist; conflating them is the classic bug.

**(a) Within a file** — `dedupeWithinFile` merges equal `dedupeKey`s by per-channel max (`apps/server/src/usage/usageScanCache.ts:406-421`).

**(b) Across the whole scan** — `UsageAggregator` keeps `#seen: Map<dedupeKey, Contribution>` and, on a hit, merges (`apps/server/src/usage/usageAggregation.ts:275-302`):
- `mergeUsageCopies` takes **max per token channel + max reported cost + max modelCalls**, keeping the *first* copy's time/model/session/speed so the record stays in its bucket (`:161-204`).
- `smallestGrokCopy` does the *opposite* (min) for Grok, because "Grok reports each turn once, complete, so real copies are equal. A larger one is a deleted transcript's pre-v17 maximum" (`:206-233`).
- Records with `dedupeKey === null` accumulate immediately; keyed records accumulate in `finish()` so all copies are merged first (`:298-299`, `:428-431`).
- Shared-session providers get a synthetic occurrence key so two genuinely equal events in different files both survive (`apps/server/src/usage/UsageService.ts:1127-1145`, `:147-170`).

**(c) Across environments (client)** — `mergeUsage(environments, expectedVersion)` (`packages/shared/src/usageMerge.ts:329-624`):
- Contract gate first: incompatible environments are excluded and reported as `contractMismatches` with `direction: "serverBehind" | "clientBehind"` (`:298-300`, `:340-355`).
- `sourceIdentity` is a **union-find** over fingerprints: two sources are one directory if either the legacy key `hostId provider resolvedHomePath volumeId` matches **or** a shared `physicalSourceId` matches (`:112-143`).
- `claimSources` picks exactly one **owner** per physical source, ordering by status `ok → partial → failed` and then by newest `readAt` (env id as tiebreak). Losers are recorded in `duplicateSources` (`:160-190`). This is the "same machine reachable twice" / "one hub, two clients" fix.
- Newer `partial` scans of the same source contribute only **cells the owner is missing** (keyed by `day|hourStart|provider|model`) — the comment is explicit that aggregates cannot be reconciled without double-counting (`:191-244`).
- Sessions are summed **per directory** (`distinctSessions`, max across partial scans), never from bucket sums (`:246-286`).
- Output rollups: totals, `providers[]` with shares, `models[]`, `daily[]`, `hourly[]` (with per-provider split), `costQuality{providerReportedShare, modelPricedShare, unpricedShare, cacheSavingsUsd}`, `categoryCost` with `unsplit = costUsd - Σcategories` clamped ≥ 0, and `speedCost.standard = costUsd - fast - ultrafast` (`:432-624`).
- `unpricedTokens` falls back to a proportional estimate for older servers that didn't send it (`usageMerge.ts:520-524`).

Limits have their own cross-environment merge: accounts are keyed by `driver:email` else `driver:credential:<fingerprint>` else env-instance (`packages/shared/src/usageLimits.ts:200-240`), and duplicate sign-ins on multiple machines collapse into one row that keeps the freshest `limits` but unions the `environments` list (`:330-425`). Hub identity is the endpoint when it's remote, else `environmentId:sourceId` (`:277-291`).

---

## 4. Cost computation

- **Rate table:** LiteLLM's `model_prices_and_context_window.json`, fetched from `raw.githubusercontent.com` with the GitHub contents API as fallback, 10s timeout, then cached to `<stateDir>/usage-model-rates.json` with a **24h TTL** and a **60s refresh floor** (`apps/server/src/usage/UsageService.ts:69-74`, `:300-350`). If the fetch fails the last table stays and `pricing.status` goes `cached` (`:345-353`).
- **Unlisted-model early refetch:** a scan that meets a priceable model the table doesn't list forces one refetch (once per model per table), so a newly released model isn't unpriced for 24h (`UsageService.ts:355-375`, `usagePricing.ts:319-325`).
- **Parsing** (`apps/server/src/usage/usagePricing.ts:168-204`): drops any entry missing input or output rates ("to avoid understating cost", `:167`); reads `input_cost_per_token`, `output_cost_per_token`, `cache_read_input_token_cost`, `cache_creation_input_token_cost`, `cache_creation_input_token_cost_above_1hr` with proportional fallbacks from the standard tier and then to input price (`:69-103`).
- **Speed**: `provider_specific_entry.fast` as a multiplier, else `_priority` rates; `_ultrafast` rates (`:115-132`).
- **Context tiers**: every `input_cost_per_token_above_<N>k_tokens` becomes a tier, sorted descending; a tier applies per *request* when the prompt exceeds the threshold, and multi-call turns compare the **average** prompt (`:134-154`, `:258-270`).
- **Aliases**: bare model names are synthesized from `provider/name` keys, first-party providers winning conflicts; identical duplicates merge, conflicting ones are dropped (`:156-204`, `:206-252`).
- **Pricing a record** (`priceUsage`, `:375-417`): user override beats everything; a `null` rate yields `unpriced` (cost 0) or `providerReported` if the provider reported a cost; otherwise category costs are computed and, when the provider reported a cost, the categories are **scaled** to the reported total so the split still sums to the number shown.
- **Cache savings**: `cachedInputTokens × (inputRate − cacheReadRate)` (`:419-428`).
- **Unpriceable models** are explicit: `<synthetic>`, and bare family names `opus|sonnet|haiku|fable` (generation-ambiguous) stay unpriced rather than guessed (`:292-300`), and Claude's bracketed context variants price at the base tier (`:286-290`).
- **User overrides** are `usagePriceOverrides` in settings, USD per million (`:38-61`; `packages/contracts/src/settings.ts:1674-1676`), editable from Usage → Model prices, with "Map to" (`usageModelAliases`) to fold a preview/alias id into a target model (`apps/server/src/usage/usageAggregation.ts:371-381`; `docs/user/usage.md` §Custom model prices).

Only Cursor, Grok, Pi, OpenCode (partly) and Claude (when `costUSD` is present) supply provider-reported costs; everything else is model-priced.

---

## 5. Persistence

**There is no usage table in SQLite.** Usage lives in state-dir JSON files:

- `<stateDir>/usage-scan-cache-v18.json` — versioned filename (`USAGE_SCAN_CACHE_VERSION = 18`) precisely so an *older* server sharing the directory cannot overwrite it; superseded names are deleted after the new file is saved (`apps/server/src/usage/usageScanCache.ts:11-35`, `UsageService.ts:536-566`).
- Content (`usageScanCache.ts:44-90`): a global interned `models[]`/`sessions[]` table plus per-file `{ size, mtimeMs, provider, records[], tailRecords[], malformedRecords[], position{resumeOffset, guardLength, guardHash}, state }`, serialized as positional tuples to keep the file small (`:245-300`).
- **Incremental resume** is the key trick: a strictly grown file resumes from `position.resumeOffset`, but only if the 64 bytes *before* that offset hash to the stored FNV-1a guard — a rewritten file fails the guard and is re-parsed whole (`apps/server/src/usage/usageTranscriptReader.ts:20-30`, `:52-58`, `:300-330`; `UsageService.ts:660-700`). `tailRecords` (an unterminated last line) stay outside the committed position and are re-read next scan (`usageTranscriptReader.ts:37-39`).
- **Parser state** for stateful formats (Codex, Pi) is persisted with the file entry, so a resumed read restores `model`, `speed`, cumulative baselines, etc. (`provider-core/src/server/usage.ts:68-77`; `codexUsage.ts:145-186`).
- **Deleted transcripts keep their usage**: the cache is the source of truth for files no longer on disk; a scan aggregates saved records in *walk order* so the first copy still decides a duplicate's bucket (`UsageService.ts:1000-1090`, comment at `:1004-1010`).
- **Retention**: `usageHistoryRetentionDays` default **92 days** (or `"unlimited"`), `packages/contracts/src/settings.ts:1419-1422`, `:1670-1672`; enforced by (i) `retentionCutoffMs` passed into every scan (`UsageService.ts:938-942`), (ii) `pruneScanCache` by file mtime (`usageScanCache.ts:394-403`), and (iii) clamping `coveredSince` so pruned history isn't reported as covered (`UsageService.ts:1198-1215`). Default rationale: "preserving Claude history after Claude's 30-day cleanup" (`docs/user/usage.md:13`).
- Writes are atomic (`writeFileStringAtomically`) behind a `Semaphore(1)` so concurrent window scans can't publish an older snapshot (`UsageService.ts:250-256`, `:536-566`).
- Also persisted: `<stateDir>/usage-model-rates.json` (rate table), `<baseDir>/usage-host-id` (stable host identity, `UsageService.ts:257-292`), and Cursor's account-usage cache (`CursorUsageAccounts.ts:82-143`).
- **Client state**: `usageByWindowAtom` family keyed by *time window only* (so re-renders don't rescan), each entry fanning out to every connected environment, with `staleTimeMs: 60_000` (`apps/web/src/state/usage.ts:41-97`; `packages/client-runtime/src/state/server.ts:1737-1763`).
- **Loading protocol** (this is the subtle part): the client first asks with `provisional: true` for the server's last saved answer, and if any source is still `refreshing` it asks again with `awaitRefresh: true` and keeps the provisional answer meanwhile (`server.ts:1741-1762`; server side: `UsageService.ts:955-975`, `:1219-1236`). A scan that reused cached files and counted nothing fresh re-runs instead of returning stale-but-final (`UsageService.ts:1224-1232`).
- **Progress model**: `usageEnvironmentProgress` yields `inactive | loading | stale | ready | partway{providers}`, and `usageProgress` turns that into a single label like "Updating Claude Code…" (`packages/client-runtime/src/state/usageProgress.ts:13-75`). `dimmed` is set when nothing has answered yet (`:62-67`).
- **Limits refresh cadence**: providers re-probe on `providerHealthRefreshInterval` (default 5 min, `packages/contracts/src/settings.ts:1146`, `:1576-1580`); the Limits tab calls `refreshProviders({ limitsOnly: true })`, which explicitly skips health/PATH/model discovery (`packages/contracts/src/rpc.ts:791-799`), and the client throttles automatic refreshes to once per 5 minutes per environment while coalescing concurrent ones (`packages/client-runtime/src/state/usage.ts:57-82`).

---

## 6. IMPORT / export — the honest answer

**There is no user-facing import, backfill, or export of usage data.** No RPC exists for it (`packages/contracts/src/rpc.ts:646-647` exposes only `server.getUsageSummary` and `server.refreshUsageRates`), and searching the web/mobile usage UIs for `csv | download | export | import` returns only unrelated JS imports. `ccusage` appears only as a *reference* in a comment about model-id tables (`apps/server/src/provider/Drivers/antigravityUsageReader.ts:80-81`).

What *is* import-like, and is worth copying:

1. **The scan is the import.** Any history already on disk inside the retention window is ingested on first open, not just new turns. Retention (92 days) exists precisely because the *source* logs (Claude: 30 days) get cleaned up before T3 is done with them (`docs/user/usage.md:13`; `usageScanCache.ts:394-403`).
2. **Multi-machine import is a first-class merge**, not a file copy: each environment scans its own machine and the client reconciles by source fingerprint (`shared/src/usageMerge.ts:112-244`). `T3CODE_HOST_ID` pins a container's identity so a container and its host don't double-count (`docs/user/usage.md:14`; `UsageService.ts:257-292`).
3. **Explicit "import" surfaces exist only for *quotas***, not tokens: "Add hub" (CLIProxyAPI) and "Add HTTP source" with a documented `version: 1` JSON schema (`docs/user/usage.md` §Connect a CLIProxyAPI hub / HTTP quota source; `packages/contracts/src/providerUsageLimits.ts:87-107`; `apps/server/src/usage/UsageLimitSources.ts`).
4. **Dedup strategy, if you did import**: per-provider `dedupeKey` (content-derived, never a row id you have to preserve), max-per-channel merge for partial copies, min-merge for Grok, occurrence indices when identical rows are legitimately distinct, guard-hash resume for appended files, and (Cursor) page-boundary overlap removal driven by the server's reported total count (`accountUsage.ts:373-393`).
5. **Export** is effectively "call `server.getUsageSummary` and read `buckets[]`" — the wire type is already a flattened, self-describing, versioned dataset (`packages/contracts/src/usage.ts:48-72`, `:159-180`).

---

## 7. UI / UX

- **Entry points:** sidebar "Usage", `mod+u`, mobile tab (`docs/user/usage.md:5`); web route `/_chat/usage` → `UsagePage` (`apps/web/src/routes/_chat.usage.tsx:5-7`).
- **Three metrics:** Cost / Tokens / Limits, with shortcuts `C`, `T`, `L`, `mod+Shift+1..4`, `Esc` (`apps/web/src/components/usage/usageShortcuts.ts:6-18`; `docs/user/usage.md:6`).
- **Windows:** 24h / 7d / 30d / 90d; **24h switches to hourly buckets** (`usageShortcuts.ts:13-18`; `UsagePage.tsx:203-212`, `:344-350`; `makeWindow(..., "hour")` at `packages/shared/src/usageFormat.ts:296-345`). Preferences persist in localStorage `t3code:usage-page-preferences:v1`, default `{ metric: "limits", windowDays: 30 }` (`usagePagePreferences.ts:6-14`).
- **Overview layout** (`apps/web/src/components/usage/UsagePage.tsx:701-1010`): giant `$X.XX` or `123M`, "· N sessions", and for cost an "API estimate" suffix with an info popover when some records are unpriced (`:711-745`). Then per-provider rows with share, sessions, provider marks (`:746-830`), a stacked `UsageProviderChart` (`:833`), token-type / cost-type / cost-by-speed share bars (`UsageShareBar`, `:883-910`), a breakdown table that switches **by model ↔ by time** (`:912-1010`), and `UsageCoverageNotice` / environment & provider filters / skeleton states (`:1152-1475`).
- **Source transparency is part of the UI**: `usageSourceMessages` renders `partial`/`failed` messages, deduped by source identity, plus one aggregate "N malformed or inconsistent usage record(s) were skipped" line (`packages/shared/src/usageFormat.ts:45-84`) — Cursor sources are always included because their failures are account-level (`usageFormat.ts:56-64`).
- **Limits tab** (`apps/web/src/components/usage/UsageLimits.tsx`, `UsageLimitsPooled.tsx`): one row per **pool** (driver), one column per account, one row per window kind, with a **pace** icon comparing spend to elapsed time (`Ahead of pace / On pace / Under pace`, `UsageLimits.tsx:46-59`; math at `packages/shared/src/usageLimits.ts:777-808`), a pace tick cut out of the bar with a clip-path so the bar's rounded ends don't re-antialias (`UsageLimits.tsx:84-108`), reset countdowns, and "Use reset" per account (`docs/user/usage.md:37`).
- **Formatting rules** (`packages/shared/src/usageFormat.ts`): USD always 2dp via `Intl` (`:11-16`, `:86-88`); counts rounded; `formatTokens` scales K/M/B/T **after** rounding so 999,999 reads `1M` not `1000K` (`:94-112`); `formatPercent` clamps edges so a non-zero share never renders `0.0%` or `100.0%` (`:114-122`); `formatDayShort`/`formatHourShort` are locale-aware and **DST-aware** — a repeated fall-back hour gets its zone name appended (`:209-247`), and `formatRelativeHourShort` renders "14:00 today / 14:00 yesterday" (`:266-294`).
- **Mobile** mirrors the three tabs with segmented controls and 24h/7d/30d/90d labels (`apps/mobile/src/features/usage/UsageRouteScreen.tsx:60-80`), plus a home-screen "Subscription usage" widget for Codex/Claude (`docs/user/usage.md:43`; `apps/mobile/src/widgets/publishSubscriptionUsage.*`).
- **Consent UI**: first open shows an access dialog per un-answered agent, listing exactly which folders a grant would expose (`packages/contracts/src/usage.ts:147-157`; `apps/web/src/components/usage/UsageAccessDialog.tsx`), and the answer is stored per instance as `usageAccess: "allowed"|"denied"` (`packages/contracts/src/providerInstance.ts:74-96`). Until then limits report `needsUsageAccess: true` rather than failing (`packages/provider-core/src/server/usageLimits.ts:134-146`).
- **Unavailable states are never silent**: `limitsNotice()` maps `unsupported` / `probeFailed` / empty windows to a human sentence and the row is hidden or annotated accordingly (`packages/shared/src/usageLimits.ts:769-780`; `:352-355`).

---

## 8. Architecture: how a provider plugs in

Yes — it is a plugin interface, but a **two-part** one (tokens vs limits), and the token half is deliberately declarative.

**Part A — token usage** (`packages/provider-core/src/server/usage.ts`). A driver exposes `usage?: ProviderUsageReader<Config, R>`:

```ts
interface ProviderUsageInstance<Config> {           // :82-88
  readonly instanceId: ProviderInstanceId;
  readonly config: Config | undefined;              // undefined when stored config is invalid
  readonly environment: NodeJS.ProcessEnv;
  readonly configured: boolean;
}

interface ProviderUsageScanInput<Config> {          // :102-108
  readonly instances: ReadonlyArray<ProviderUsageInstance<Config>>;
  readonly settings: ServerSettings;
  readonly windowStartMs: number;
  readonly retentionCutoffMs: number;
  readonly awaitRefresh: boolean;
}

interface ProviderUsageScan {                       // :90-100
  readonly dir: string;
  readonly volumeId?: string; readonly hostId?: string;
  readonly status?: UsageSource["status"];
  readonly message?: string;
  readonly files: readonly { path: string; records: readonly UsageRecord[] }[] | null;
  readonly refreshing?: true;
}

type ProviderUsageReader<Config, R> =               // :118-147
  | ({ readonly kind: "transcripts"; readonly provider: UsageProviderKind;
       readonly format: TranscriptUsageFormat<unknown>;
       readonly resolveServiceTiers?: (records: readonly UsageRecord[])
         => Effect<ReadonlyMap<UsageRecord, UsageSpeed>, never, R>;
       readonly directories: (instance: ProviderUsageInstance<Config>,
         options: { readonly awaitRefresh: boolean })
         => Effect<ReadonlyArray<{ dir: string; fileName?: string; refreshing?: true }>, never, R>; }
     & { readonly rateModel?: (model: string) => string })
  | ({ readonly kind: "scan"; readonly provider: UsageProviderKind;
       readonly scan: (input: ProviderUsageScanInput<Config>)
         => Effect<ReadonlyArray<ProviderUsageScan>, UsageReadError, R>; }
     & { readonly rateModel?: (model: string) => string });
```

…and the `transcripts` half is a **format descriptor**, which is the actual extension point most providers use (`:61-80`):

```ts
interface TranscriptUsageFormat<State> {
  readonly selectFields: SelectedFields;                    // prunes JSON before the parser sees it
  readonly usageMarkers: readonly [string, ...string[]];    // ASCII prefilters
  parseLine(line: string, state: State): readonly UsageRecord[];
  parseProjected(projected: unknown, state: State): readonly UsageRecord[];
  readMalformedRecords?(state: State): readonly number[];
  readonly state?: { initial: () => State; schema: Schema.Codec<State, unknown> }; // resumable
  readonly sharedSessionsAcrossFiles?: true;                // enable cross-file dedupe
}
```

Two optional hooks complete it: `rateModel(model)` remaps a recorded id onto a rate-table name (Pi: `packages/provider-pi/src/server/usage.ts:133`; Cursor: `accountUsage.ts:33-39`), and `resolveServiceTiers(records)` retroactively resolves a speed tier the log didn't record (`UsageService.ts:1064-1104`).

The host does everything else: enabled+consented instance selection (`UsageService.ts:378-420`), directory resolution/dedup/`realPath`/volume-id, incremental caching, cross-file dedupe, pricing, bucketing, retention pruning. **A new provider = one file with a `format` + a `directories()` (or a `scan()`).**

**Part B — limits** is not a reader interface; it's a callback pair on the driver/snapshot:

```ts
// provider side (e.g. packages/provider-core/src/server/snapshot.ts producers)
checkUsageLimits: (input) => Effect<ServerProviderUsageLimits, E, R>
onUsageLimits?: (update: ProviderUsageLimitsUpdate & { checkedAt: string }) => Effect<void>
```

with shared helpers that encode the invariants: `clampPercent`, `makeUsageLimits` (sorts session→weekly→monthly→other), `makeUnavailableUsageLimits`, `applyUsageLimitsUpdate` (merge-by-id, preserve `resetsAt`, never resurrect windows from an `unsupported` state), `resolveUsageLimitsAfterProbe` (keep last-good bars on `probeFailed`, never let an older `checkedAt` win), `needsUsageAccessLimits`, `withUsageAccess` (`packages/provider-core/src/server/usageLimits.ts:13-146`).

Wiring examples: Claude registers `usage: claudeUsageReader` (`ClaudeDriver.ts:105`) and supplies `onUsageLimits: (update) => snapshot.applyUsageLimits(update)` (`:201`); Codex converts RPC snapshots into the same contract (`codexUsageLimits.ts:116-134`); Muse emits from its adapter (`adapter.ts:1408`).

---

## 9. Quality assessment — what to port, what to avoid

**Genuinely good, port it:**

1. **Two-sided version gate.** `USAGE_CONTRACT_VERSION` + `USAGE_MERGE_COMPATIBLE_SINCE` lets v4–v6 clients/servers interoperate instead of breaking (`usage.ts:8-10`, `usageMerge.ts:298-300`). Forward-compatible arrays mean unknown variants are skipped, not fatal (`usage.ts:169`, `ForwardCompatibleArray`).
2. **Cost provenance as data** (`costSource`, `unpricedRecords`, `unpricedTokens`, `costQuality`, `unsplit`). This is why the UI can say "API estimate excludes X% unpriced records" instead of lying (`UsagePage.tsx:724-745`).
3. **Source fingerprint + single-owner claim.** This is the correct, general answer to "same logs seen from two places" (`usageMerge.ts:112-244`).
4. **Incremental file cache with a guard hash + persisted parser state.** Cheap rescans of 1.4 GB across 1,500 files, correct on truncation/rewrite (`usageTranscriptReader.ts:20-30`, `usageScanCache.ts:44-90`).
5. **`provisional` → `awaitRefresh` escalation** with `coveredSince` coverage tracking. The client never shows "no usage" while a scan is pending, and never shows a partial scan as final (`UsageService.ts:955-975`, `client-runtime/src/state/server.ts:1741-1762`).
6. **Consent as a first-class setting** (`usageAccess` + `UsageAccessRequest` + `needsUsageAccess`), with the exact folders disclosed before reading.
7. **Limits: stable window ids, merge-by-id, last-good-on-failure, pooled accounts, pace vs elapsed, credential fingerprint for dedupe.** All of it is directly reusable (`provider-core/src/server/usageLimits.ts`, `shared/src/usageLimits.ts:562-808`).
8. **LiteLLM pricing with context tiers, speed tiers, and override/alias layering** (`usagePricing.ts`).

**Avoid / do differently:**

1. **8 bespoke parsers with reconciliation logic.** Codex's cumulative rewind/restart/replay/fork-copy handling is ~200 lines of state machine (`codexUsage.ts:196-470`), OpenCode has a fork-boundary SQL walk (`usage.ts:225-300`), Antigravity hand-decodes protobuf (`antigravityUsageReader.ts:19-75`), Cursor re-implements page-overlap removal with KMP (`accountUsage.ts:100-130`, `:373-393`). Each is a maintenance liability tied to someone else's log format. If Zeron controls its own harness transcripts, **emit normalized usage yourself** and treat external logs as best-effort.
2. **Whole-file JSON cache rewritten per scan** with 18 versioned filenames and interned string tables (`usageScanCache.ts:11-35`). In Rust with SQLite you get atomic, incremental writes and cheap pruning for free.
3. **`dedupeKey` as an opaque provider-defined string.** It's flexible, but it also means Grok needs a *different merge function* than everyone else (`usageAggregation.ts:206-233`). Prefer an explicit `{ key, merge: max|min|exact }` or a normalized `(provider, session, requestId)` triple.
4. **In-memory `#seen` map over the whole scan** (`usageAggregation.ts:244`). Fine at their scale, but with SQLite you'd make dedupe a unique index and get idempotency for free — which is exactly what a real import/export feature needs.
5. **Windows/WSL mount archaeology** (`readPhysicalSourceId`, `/proc/self/mountinfo`, drvfs casing — `usageTranscriptReader.ts:148-280`). Only worth it if you support that exact deployment.
6. **The `*Copy.ts` sibling-module convention** for translations (`docs/internals/14_i18n.md:21`; `shared/src/usageFormatCopy.ts`, `usageLimitsCopy.ts`) — it exists because the server must stay English; if Zeron formats server-side, decide that boundary once.
7. **Cost as `f64` USD end-to-end.** They round per bucket to 1e-6 (`usageAggregation.ts:486-488`), which is defensible for display but accumulates drift across merges. Consider integer micro-dollars.

---

## Design lessons for Zeron

Zeron already has the raw material but throws most of it away: `AgentEvent::Usage { input_tokens, output_tokens }`, `ContextUsage { tokens, window }`, `PlanUsage { windows: Vec<AgentUsageWindow{label, used_fraction, resets_at}>, plan_label }` (`zeron/crates/proto/src/agent.rs:1020-1038`, `:1345-1356`; `zeron/crates/proto/src/entities.rs:1544-1548`), and the Claude wire parser keeps only two counters (`zeron/crates/harness/src/claude/wire.rs:253-258`) — no cache-read/cache-write, no model attribution, no reasoning split, no cost, no persistence.

1. **Split the live path from the history path, and make history a table.** Live events update "now" (context %, plan windows). History should be `usage_record(provider, harness, model, rate_model, session_id, ts_ms, uncached_in, cache_read_in, cache_write_in, output, reasoning, reported_cost_micros, speed, dedupe_key UNIQUE)` in zeron's existing `rusqlite` store. Everything else (day/hour buckets, provider/model rollups, cost) becomes a query or a materialized view — and "import" becomes `INSERT OR IGNORE` over a replay, which is the feature t3code can't offer.

2. **Emit richer usage at the harness boundary, once.** Extend `AgentEvent::Usage` with `cache_read_input_tokens`, `cache_creation_input_tokens`, `reasoning_tokens`, `model`, `session_id`, and `cost` (nullable) — the four fields that make cost and cache-hit-rate possible. t3code proves these are stable across all 8 providers (`UsageTokenTotals`, `packages/contracts/src/usage.ts:33-42`) and that `reasoning ⊆ output` must be enforced at the type level (`provider-core/src/server/usage.ts:39-47`).

3. **Write a per-file cursor table, not a whole-file cache.** `usage_cursor(path PRIMARY KEY, size, mtime_ms, provider, resume_offset, guard_hash, parser_state_json, last_seen_ms)`. Resume only if the 64 bytes before `resume_offset` still hash to `guard_hash`; otherwise re-parse whole (`usageTranscriptReader.ts:20-30`). This one trick is what makes "scan 90 days of my logs on first open" acceptable.

4. **Cost = one fetched rate table + explicit provenance.** Fetch LiteLLM's `model_prices_and_context_window.json` on a timer with a state-dir cache and a 24h TTL, keep `status: fresh|cached|unavailable` plus `knownModels` on the wire, and store `cost_source ∈ {provider_reported, model_priced, unpriced}` per record. Never render a dollar figure as if it were complete: carry `unpriced_records`/`unpriced_tokens` so the UI can say "excludes N% unpriced" (`usage.ts:105-112`, `usagePricing.ts:375-417`). Also port the small but important rules: context-window tiers apply *per request* (use the average for multi-call turns, `usagePricing.ts:258-270`), cache reads fall back to input price, 1h cache writes have their own rate, and bare family names (`opus`, `sonnet`) stay unpriced rather than guessed (`:292-300`).

5. **Make dedupe a property of the record, and make it idempotent.** Content-derived key (never a row id), and a per-provider merge policy: `max per channel` for partial copies (Claude), `min` for "turn reported once, completely" providers (Grok), `occurrence index` when identical rows are legitimately distinct (Cursor/OpenCode shared sessions). Then importing the same log twice is a no-op, and re-scanning is free (`usageAggregation.ts:161-233`, `UsageService.ts:1127-1145`).

6. **Plan/limit windows need `id + kind + label + used_percent + resets_at + window_duration_mins` — and a merge that never regresses.** Zeron has `label/used_fraction/resets_at` only. Add stable `id` (so partial stream updates merge instead of replacing), `kind` (session|weekly|monthly|other, so pooling and sort order are mechanical), and `window_duration_mins` (which is what makes "am I ahead of pace?" computable: `usedPercent - elapsed*100`, ±5% dead band — `shared/src/usageLimits.ts:777-808`). Keep last-good bars on probe failure and refuse older `checkedAt` (`provider-core/src/server/usageLimits.ts:113-131`).

7. **Fingerprint accounts, not instances.** Pooling is only correct if you can answer "is this the same account?" — `driver:email` else `driver:credential:<sha256>` (`shared/src/usageLimits.ts:200-210`). Zeron's account model (`crates/engine/src/agent_accounts/`) is the right place to mint that fingerprint once.

8. **Consent before reading credentials.** Follow t3code's `usageAccess: unset|allowed|denied` per instance, with `paths[]` disclosed in the ask and `needs_usage_access` returned instead of an error (`providerInstance.ts:74-96`, `usage.ts:147-157`, `usageLimits.ts:134-146`).

9. **Design the export format now, because it's the import format.** A versioned `UsageSummary { contract_version, since, until, timezone, buckets[], sources[] }` is already a perfect export payload (`usage.ts:159-180`). Also bump-version the *cache file name* (`usage-scan-cache-v18.json` → v19) rather than mutating in place, so a newer binary and an older one can share a state dir without destroying history (`usageScanCache.ts:11-35`).

10. **Retention is a product decision, not a cleanup detail.** t3code keeps 92 days precisely because Claude deletes at 30 (`docs/user/usage.md:13`). For Zeron: default to something ≥ 90 days, make it `unlimited`-able, and make pruning operate on the cursor/record table by `ts_ms`, clamping any "we have scanned since X" coverage marker so pruned history is never reported as covered (`UsageService.ts:1198-1215`).

11. **Budget for the UI states, not just the numbers**: `loading | stale | partway(providers) | ready | inactive` plus "Updating Claude Code…" wording (`usageProgress.ts:13-75`), a `provisional` fast answer while a slow scan finishes (`server.ts:1741-1762`), and per-source warnings ("3 malformed records skipped", "this directory is unreadable") deduped by source identity (`usageFormat.ts:45-84`). A usage screen that silently drops 4% of records is worse than one that says it did.

12. **Skip entirely (for now):** CLIProxyAPI/HTTP-quota hubs, reset-credit redemption, Windows↔WSL physical-handle identity, and per-provider log parsers for tools you don't launch. Those are ~60% of t3code's usage code surface and ~0% of the value for a greenfield Rust app whose own harness can record truth.