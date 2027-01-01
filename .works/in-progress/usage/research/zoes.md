# Khảo sát: usage trong zoes

> Báo cáo khảo sát gốc, do chat con Pi `deepseek/deepseek-flash` viết ngày 01/01/2027, chỉ đọc code. [← README](../README.md)
> Các kết luận then chốt đã được kiểm lại bằng tay. Số dòng là tại thời điểm khảo sát và có thể đã lệch: tìm theo tên symbol.

# zoes survey — what it can teach `spec.md` (khi khảo sát còn ở `zeron/docs/usage.md`)

Base: `~/Workspace/Personal/orchestration-tools/zoes`. Every claim below carries `file:line`.

---

## 1. What usage features zoes has

| Feature | zoes state | Evidence |
|---|---|---|
| Plan/rate-limit windows | **Yes**, the only shipped usage feature: per signed-in *account*, `Session` (5h) + `Week` + per-model weekly limits + `extraUsage` (credits) | `packages/pocketd/internal/accounts/usage.go:20-35`, `claude_usage.go:12-72`, `codex.go:37-52`, `antigravity.go:465-510` |
| Per-turn tokens | **Partial**: `TurnUsage{input,output,cacheRead}` on a `result` timeline item, shown only under a completed reply; populated by pi and ACP backends only | `packages/pocketd/internal/proto/proto.go:132-136`, `pi/event.go:348-355`, `acp/session.go:969-990`; wire to UI `packages/desktop/crates/agents/src/items.rs:74-80` |
| Per-turn cost | **No** — no pricing table, no dollars for model spend anywhere (`$` appears only for Instabox hourly sandbox price, `packages/desktop/crates/pocket/src/sandbox/kind.rs:61-71`) | `rg -i 'pricing\|cost_usd\|micros'` over pocketd/desktop/protocol finds nothing |
| History / aggregation | **No ledger, no history.** Usage is a live map per account, never accumulated | `usage.go:66`, `accounts.go:173-174` |
| Import / export | **None** | no code |
| Multi-device | **None for usage**: each host's pocketd owns its own limits; desktop fans out per host and merges nothing | `packages/desktop/crates/pocket/src/accounts.rs:528-537` |
| Mobile | **iOS**: per-account limits panel + reply token footer. **Android**: nothing (no `Account`/`Usage` wire types at all) | `packages/ios/.../FeatureChat/AccountPanel.swift:7-127`, `Wire/Workspace.swift:138-166`, `Wire/Timeline.swift:178-186`, `ChatModel/Rows.swift:310-324`; Android: `rg 'fiveHour\|AccountPanel' packages/android` → none |
| Auto-switch / fallback at a limit | **Yes**, the main *consumer* of the window data: per-account switching, per-model backup chain, return to the original model after reset | `accounts/pick.go:57-124`, `daemon/switch.go:59-155`, `daemon/backup.go:26-105` |
| Per-goal token budget | Displays tokens used vs budget reported by Claude's own `/goal`, not computed by zoes | `packages/desktop/crates/pocket/src/chat/composer/goal.rs:22-30,132-135` |
| Context-window occupancy | Yes (`tokens_used`/`context_window`), separate from billing | `pocketd/internal/claude/window.go:16-54`, `pi/session.go:611,677-679`, `codex/session.go:379-380` |

Notable *absence* worth knowing: Claude and Codex turns contribute **zero** per-turn tokens (Claude's transcript `message.usage` is parsed only for context, `claude/transcript.go:45-49` + `window.go:47-53`; Codex's `tokenUsage.total` is read only for `last.totalTokens`, `codex/session.go:334-347,379-380`).

## 2. Data sources

**Claude — its own CLI's control protocol, not HTTP, not logs.**
- Probe = `claude -p --input-format stream-json --output-format stream-json --verbose --no-session-persistence --settings '{"disableAllHooks":true}'`, then `control_request{"subtype":"initialize"}` → `control_request{"subtype":"get_usage","skip_behaviors":true}` → reads `control_response.response` (`internal/catalog/catalog.go:45-46,126-160`, argv built at `:156` with `--strict-mcp-config --setting-sources ""`). Comment: "Asks without a prompt, so it costs no tokens; no hooks, so the user's don't take it for a session" (`catalog.go:44`).
- Env is rebuilt per account: strips inherited `CLAUDE_CONFIG_DIR`, `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN` and injects the account's own (`claude_usage.go:74-81`); wired in `cmd/pocketd/serve.go:321-328`. Test: `claude_usage_test.go:135-144`.
- Response shape: `rate_limits_available`, `rate_limits.five_hour|seven_day|seven_day_sonnet|model_scoped[]` with `utilization|percent`, `resets_at|resetsAt` RFC3339; `extra_usage{is_enabled,monthly_limit,used_credits,utilization}` (`claude_usage.go:39-72`), fixture `claude_usage_test.go:14-19`.
- Live: Claude's stdout `rate_limit_event` (`status: allowed|rejected`, `rateLimitType`, `resetsAt`, `utilization`, `unifiedWindows.five_hour/seven_day`) is folded into the same `Usage` and pushed through a reporter bound at process start (`daemon/stream.go:391-407`, `daemon/presence.go:138-141`). This is the "updated during a turn" path, mirroring our §7.2.
- The original design used `GET https://api.anthropic.com/api/oauth/usage` with `anthropic-beta: oauth-2025-04-20` (`docs/designs/2026-10-13-accounts.md:28`); it is gone from the code — the CLI probe replaced it.

**Codex — HTTP, read-only token.**
- `GET https://chatgpt.com/backend-api/wham/usage`, headers `Authorization: Bearer <access_token>`, `ChatGPT-Account-Id` from `<CODEX_HOME>/auth.json` (`codex.go:16-17,49`); `rate_limit.primary_window|secondary_window{used_percent, reset_at}` → `Window{Percent: used_percent, ResetsAt: reset_at*1000}` (`codex.go:57-74`).
- **Never refreshes tokens**: if the JWT `exp` has passed the probe returns `token expired` and the UI shows the last values stale plus "Usage returns after its next session" (`codex.go:39-42,84-88`, `desktop/.../accounts.rs:412`).

**Antigravity — a CLI subprocess with a version gate.**
- `agy --print /usage --output-format json --print-timeout 10s --settings {"disableSlashCommands":false} --disable-slash-commands=false --log-file …` (`antigravity.go:313-315`), argv asserted verbatim in `e2e/antigravity_usage_test.go:51-62`.
- Parses `command.data.groups[].buckets[]` with `window:"5h"|"weekly"`, `remaining_fraction` → `Percent = (1-remaining)*100`, `reset_time` epoch = "no reset" (`antigravity.go:442-510`); fixture `accounts/testdata/agy-usage.json`.

**Not sources:** no provider log-file parsing for spend; `~/.claude/projects` is read only for the timeline/context (`claude/projects.go:44-62`), never for usage. Codex `token_count` rate limits are explicitly out of scope (`docs/designs/2026-10-13-accounts.md:40`).

**Cadence / caching / backoff**
- steady: 4 min per account (`usage.go:37-38,144-147`); manual refresh: 1 min floor (`claude_usage.go:139-141`); Antigravity floor 5 min from probe start (`antigravity.go:25-26,341-347`); desktop polls every 300 s only while visible (`desktop/.../accounts.rs:17`, `main.rs:201-202`, visibility gate `accounts.rs:492-503`); phone `account.list` re-fetches when older than 8 min, waiting ≤5 s (`workspace/accounts.go:52-85`, `wsserver/workspace.go:60-61,826-834`).
- failure backoff: `delay = min(1h, max(5m, 2·delay))` + `retry` timestamp; cancelled-by-client does **not** count as failure (`claude_usage.go:101-105,163-190` test).
- single in-flight CLI probe with a **separate** 10 s queue wait so queueing never eats the probe's 10 s deadline (`claude_usage.go:113-124,150`; test `:208-231`); HTTP client 10 s (`usage.go:40`); agy 12 s (`antigravity.go:25,303`); desktop op timeout 15 s (`accounts.rs:19`).
- single-flight sharing across callers `ReadAll` sorts unknown-usage accounts first and skips any read younger than `readEvery` (`usage.go:82-113`; test `pick_test.go:246`).

## 3. Data model and wire protocol

```go
type Window struct { Percent float64 `json:"percent"`; ResetsAt int64 `json:"resetsAt,omitempty"` } // ms, 0 = none
type Usage struct { Session, Week *Window; Models []ModelLimit; ExtraAvailable *bool;
                    At int64; ModelsAt int64 `json:"-"`; Stale bool }
type ModelLimit struct { Name string; Window }           // "Opus", "Sonnet"
```
`usage.go:20-35`, `claude_usage.go:12-15`.

**Unit traps (different per source — ours must pick one):**
- Claude CLI `utilization` is **0..100** (`claude_usage.go:27-37`); Claude stream `rate_limit_event.utilization` is **0..1** and multiplied by 100 (`daemon/stream.go:322-333`); Codex `used_percent` is 0..100 with `reset_at` in **seconds** (`codex.go:65-74`); agy is a **remaining fraction** (`antigravity.go:501-510`); `resetsAt` comes as RFC3339 (CLI), unix seconds (stream, Codex — `stream.go:335-340` heuristically treats `<1e12` as seconds), or RFC3339 with epoch meaning none (agy).

**Wire to desktop (ops JSON, per host):** `ops.Msg` carries `accounts []accounts.Account`, `autoSwitch *bool`, `claudeUsage *bool`, `backups` (`ops/ops.go:100-106`; reply built `launch/accounts.go:77`). Desktop mirrors it in `daemon/daemon.rs:90-140` (`Account{id,provider,label,email,plan,signed_in,default,running,usage,expired,pending,error,same}`, `Usage{session,week,extra_available,at,stale}`, `Window{percent,resets_at}`), all `#[serde(default)]`, and treats **absent optional fields as "older daemon"** rather than a version (`daemon.rs:47-56`, `desktop/.../accounts.rs:489` "Older daemons would also poll Claude Code…", test `:758-772`).

**Wire to phone (workspace.v1):** `account.list` → `Account{…, fiveHour?:Usage, week?:Usage}`, `Usage{pct 0..100, resetsAt?: unix seconds}` (`pocketd/internal/proto/workspace.go:129-157`, `workspace/accounts.go:16-48`, doc `docs/mobile/protocol.md:144-150`), TS schema `packages/protocol/src/workspace.ts:8-19`, iOS `Wire/Workspace.swift:138-166` with `percent: Int { clamp(pct,0,100) }` (`:149`) and test `Tests/WireTests/UsageTests.swift:4-8`. Phone refetches if older than 1 min (`docs/mobile/protocol.md:149`).

**Per-turn tokens on the timeline:** `result` item gets optional `usage: TurnUsage{inputTokens, outputTokens, cacheReadTokens?}` (`proto.go:132-136,204-205`; TS `protocol/src/timeline.ts:70-75,98-104`; iOS `Wire/Timeline.swift:178-186,199`; desktop `agents/src/items.rs:74-80`), projected to `chat::Usage{input,output,cache_read}` (`desktop/crates/chat/src/chat.rs:246-251`, `timeline.rs:292`), summed over a reply's turn range including steered turns (`chat/src/rows.rs:473-489`).

## 4. Storage / persistence / retention

- Usage is **memory-only**: `Store.usage map[string]Usage` + `hits map[string]hit` (`accounts.go:173-174`), `usage.go:66`; rebuilt by a probe after every pocketd restart. Only durable state in `accounts.json`: account identities, defaults, `autoSwitch`, `claudeUsage`, `backups` (`accounts.go:140-152`).
- Consent is stored **per machine** in that index and deliberately not shared: test `TestClaudeUsageNeedsPermissionOnThisMachine` asserts a fresh store on another machine is off and that revoking clears only Claude's entries, leaving Codex limits intact (`accounts_test.go:452-480`; desktop mirror test `accounts.rs:758-772`).
- Revoking drops the cached usage map entries for that provider and invalidates in-flight reads without resetting retry intervals (`usage.go:122-138`).
- Unrelated retention patterns in the same codebase: orchestrator DB prunes closed sessions after 15 days (`pocketd/internal/orch/store.go:100-143`), events.jsonl stats reader tolerates malformed lines by counting `Skipped` (`pocketd/internal/events/stats.go:31-52`).

## 5. UI / UX

**Composer account chip** (chat-only agents, shown even with a single account — `accounts.rs:201-208`, `account_chip.rs:68-77`): provider icon + name + mini bar + **peak percent** of 5h/week; tone `Warn` ≥80, `Bad` at 100 (`desktop/.../accounts.rs:312-331`, `account_chip.rs:118-124`).

**Chip popover "usage" page** (`chat/composer/account_chip/usage.rs`):
- Two blocks "5-hour limit" / "Weekly limit": `NN% used`, bar, `NN% remaining`, "Resets in 2h 10m" (`:12-29,99-103`); "Extra usage available/unavailable" (`:104-107`).
- States: consent not granted → "Show usage on {machine}?" + **Allow** button (`:51-54,38-48`); stale → "Showing last known usage" (`:56`); unknown → "No limits reported yet" (`:57`); otherwise "Usage checked 2 min ago" (`accounts.rs:440-447`); spinning while `checking`.
- "Switch account · N more ›" page with ✓ on current, signed-out disabled (`ios .../AccountPanel.swift:71-96`, desktop `account_chip/switch.rs`).

**Settings → Accounts**: per-account meters labelled `5h` / `Week`, dimmed when stale, tags `Limited` / `Token expired` / `As of Fri 14:05` (`settings/accounts.rs:54-82`; `accounts.rs:386-398`), subline "Usage returns after its next session" for expired tokens (`accounts.rs:401-414`), opt-in row "Claude Code usage access" (`settings/accounts.rs:313-314,396-406`), footer copy "Zoes checks Codex and Antigravity usage every 5 minutes while open" (`:338` — note it quietly omits Claude's different cadence).

**Reply footer**: `1.2k input · 540 output · 3.4k cache read` after the duration and before the timestamp, shown only when the turn reported usage (`desktop/.../chat/meta.rs:13-20,109-140`; formatting `agent_detail::thousands`: `<1000` plain, else `{:.1}k`, `agent_detail.rs:31-33`); absent when unknown (test `meta.rs:177-183`). Each agent-initiated turn gets its own footer (`rows.rs:1076-1087`), a steered reply sums all its turns (`rows.rs:1310-1317`).

**Formatting / thresholds**: percent is `round().clamp(0,100)` whole number (`accounts.rs:319-322`); countdown `45m` / `2h 10m` / `3d 4h` with minutes rounded **up** (`accounts.rs:333-340`, test `:954-960`); reset time "14:05" today else "Fri 14:05" (`:431-437`); at 100% shows "back 14:05" and the account gets a `Limited` tag (`:417-427,393`); counts relative "Usage checked N min ago" (`:440-447`). iOS bar: amber ≥75%, red ≥90% (`AccountPanel.swift:108-127`), i.e. **different thresholds from desktop's 80/100** — a cross-surface inconsistency they shipped.

**Not present in any UI:** pace (ahead/on-pace/under), "runs out in…", spend in dollars, daily/weekly charts, notifications or threshold events driven by usage.

## 6. Notable correctness tricks

1. **Windows that have reset are dropped, not shown at 100%.** `open()` nil-s out any window whose `resetsAt < now` (`usage.go:141-153`); `full()`/`Near()`/`Limited()` all require `ResetsAt == 0 || ResetsAt > now` (`backup.go:69-71`, `pick.go:43-48`). Tests `pick_test.go:144-152,236-244`, `accounts_test.go:421-424`.
2. **A partial report replaces only the window it names.** The live reporter keeps the other window with `cmp.Or` (`claude_usage.go:201-204`); a probe result is merged **under** a newer stream report for the same window (`:171-176`); test `claude_usage_test.go:77-102` ("prefers newer reports"), stream parsing test `daemon/stream_test.go:126-139` (ignores `utilization: -1`, empty windows, `overage`).
3. **A failed probe never erases the last good value**, it only sets `Stale` (`usage.go:68-73`), and refreshing one account leaves others untouched (`accounts_test.go:267-292`). If a stream report changed the same window while the probe was in flight, the failure is ignored rather than marked stale (`claude_usage.go:161-168`).
4. **Probe results are validated against the login they were for.** Drop if the account was signed out/re-created mid-read (`claude_usage_test.go:104-118`), if the process's login no longer matches the current one (`claude_usage.go:184-205`; tests `:121-133`, `:192-206` — same email switching **organization** is a different person), if the sandbox token file was replaced mid-read (sha256 + `os.SameFile`, `daemon/daemon.go:208-225`; tests `accounts.rs` mirror `claude_usage_test.go:146-161`, `accounts_test.go:392-437`), or if the login is a sandbox login (never probe the profile behind it, `claude_usage.go:134-137`; test `:233-252`).
5. **Per-machine, per-provider consent, checked inside the reporter** so a stale closure cannot write usage after revocation (`claude_usage.go:186-190`; `usage.go:122-138`).
6. **Refusal latch beats missing readings.** A turn that ends at a limit records `Hit(provider, id, limit)`; with no `resetsAt` it guesses 5h or the account's session-window reset (`pick.go:125-150`); it is cleared only when a turn succeeds (`daemon/stream.go:409-415`) or `Forgive` finds a fresher reading that is free (`backup.go:165-181`). Tests `pick_test.go:184-206`, `stream_test.go:110-124`, `daemon/route_test.go:190-210`.
7. **Unknown usage ranks last but is not a reason to move.** `Roomy` never migrates off a working account to one whose usage was never read (`pick.go:101-124`; test `pick_test.go:154-163`). Near-limit marks: **85% session / 95% week** (`pick.go:36-48`; test `:208-235`). Duplicate people (email+org) are never switched to (`accounts.go:132-140`, `pick.go:107-112`, test `pick_test.go:165-183`).
8. **Return-to-original-model scheduling**: `Left{At, Until, Shown, Tries}` with 10 min → doubled → 4 h backoff when no reset is known (`state/state.go:31-46`, `daemon/backup.go:18-37`), and a return only happens when the account reading is newer than the limit hit (`backup.go:26-31`).
9. **Probe env isolation + attribution gate**: `ClaudeUsageEnv` (`claude_usage.go:74-81`) and `canReportClaudeUsage` (`daemon/daemon.go:208-225`) ensure a chat started with an exported OAuth token cannot poison the stored login (`e2e/sandbox_usage_test.go:43-66`).
10. **Subagent tokens are *not* counted as spend.** Sidechain lines are filtered out of main-chain context (`claude/transcript.go:236-238`, `window.go:47-53`) and mapped only to a per-call `tool_tokens` context number (`claude/subagents.go:34-42`; tests `subagents_test.go:85-100`). pi reads its subagent's `usage.contextTokens` only (`pi/subagent.go:43-46`). This is the gap our §5.1 deliberately closes.
11. **Claude repeats wire lines.** The fake CLI emits the same `assistant` message twice (`e2e/fakeclaude/chat.go:329-334`) and emits `rate_limit_event` in `unifiedWindows` *and* top-level form (`:289-292`) — real duplication on Claude's wire, which is what our `Merge::Max` dedupe key exists for.
12. **Antigravity specifics** (worth copying for probe hardening): version gate cached by **binary path+mtime** (`antigravity.go:404-416,278-311`); an old `agy` answers `/usage` by sending it to the model as a prompt, so it is latched off after one attempt (`:41-42,328-334`); a model's answer to `/usage` is rejected by requiring `num_turns == 0` (`:465-472`); "no meter beats a false 100%" — disabled or absent buckets are skipped (`:477-482`); API-key logins (`exit 2`) report no quota (`:330-336`).
13. **Path safety** for transcript discovery: symlink-resolved containment check before reading a saved path (`claude/projects.go:25-42`) and the cwd→dirname dash encoding retried with the resolved path (`:44-62`).
14. **Context-window inference** (not billing but reusable model normalization): longest known model-id prefix, `[1m]` suffix, hook id with `[1m]`, and `used > window ⇒ 1M` fallback (`window.go:7-40`; test `window_test.go:5-35`).

## 7. Testing approach worth copying

- **Real-shape fixtures, sanitized**: `accounts/testdata/agy-usage.json`, `agy-signed-out.json`; fake `agy` shell script writes its own argv to a file so the test can assert exact flags (`e2e/antigravity_usage_test.go:50-81`), plus "without agy, Antigravity isn't listed" (`:83-91`).
- **Deterministic time via `synctest.Test`** for cadence, backoff and queueing: `claude_usage_test.go:31-75` walks 59 s / 1 min / 4 min / 5,10,20,40,60,60 min and asserts exact probe counts; `:166-190` cancellation ≠ failure; `:208-231` queue wait excluded from deadline.
- **Race and identity tests written as named regressions**: "shares one read and prefers newer reports" (`:77`), "drops a read across revocation" (`:104`), "drops late reports from a replaced sandbox login" (`:146`), "same email switches organizations" (`:192`), "revokation clears only Claude" (`accounts_test.go:452`).
- **Scripted fake agent at the protocol level**: `fakeclaude` only answers `get_usage` when the real args the CLI needs are present — `--no-session-persistence` and `--strict-mcp-config` (`e2e/fakeclaude/chat.go:140-142`) — a **capability guard** that catches a probe losing its safety flags; `usage.json` per account overrides limits (`:146-149`); a `full` file makes the next turn fail at a limit with `rate_limit_event` + `<synthetic>` API error exactly like Claude (`:327-336`); prompt `report-usage` emits a live `rate_limit_event` (`:287-293`).
- **e2e through the real launch path**: consent default-off, per-account attribution, revocation, sandbox token (`e2e/sandbox_usage_test.go:25-88`), and limit-driven moves (`e2e/limit_test.go:51-118`).
- **UI unit tests for the boring parts**: thresholds/formatting/countdowns/tags/subline (`desktop/.../accounts.rs:758-1100` — e.g. `:907-913` "a meter reads full from 100 and high from 80", `:954-960` countdown units), reply label formatting (`meta.rs:177-183`), `worked()` summing steered turns (`rows.rs:1310-1331`), iOS clamping (`UsageTests.swift:4-8`).

## 8. Comparison with `spec.md` (khi khảo sát còn ở `zeron/docs/usage.md`), section by section

### (a) What zoes does that our spec lacks or does worse → concrete changes

**§2 Current state / §8 Plan limits — the probe path.** Our §2 says "HTTP probes per harness" and §8.1 assumes we keep them. zoes moved *from* HTTP (`api.anthropic.com/api/oauth/usage`, `docs/designs/2026-10-13-accounts.md:28`) *to* the agent CLI's own `control_request get_usage` (`catalog.go:126-160`), which (a) sends no prompt and costs no tokens, (b) uses the CLI's own token refresh, (c) disables hooks and session persistence, (d) exposes `extra_usage` and `model_scoped` windows the HTTP endpoint also had but that we don't model. Add to §7.2/§8.1: *"Claude window probes may run `claude -p … get_usage` instead of (or as fallback for) direct HTTP, so Zeron never handles/refreshes OAuth tokens."* Evidence: `catalog.go:44-46,126-160`, `claude_usage.go:74-81`, CHANGELOG line 6 (opt-in added late, #1127).

**§8.1 Window model.** Add:
- `seven_day_sonnet` / `model_scoped[]{display_name, utilization, resets_at}` → these are per-model weekly windows (`claude_usage.go:44-67`); our `id` list mentions `seven_day_opus` but not the general scoped list.
- `extra_usage{is_enabled, used_credits, monthly_limit, utilization}` → `ExtraAvailable *bool` as a "credits exhausted / available" flag (`claude_usage.go:53-62,66-71`, shown in UI `account_chip/usage.rs:104-107`). Our spec's `UsageWindowKind` has no Monthly-credits concept and §13.1 Limits tab has no "extra usage" row.
- Antigravity groups/buckets with `disabled` and `remaining_fraction` are already mirrored in our `crates/proto/src/plan_usage.rs:23-72` — good; but zoes' rule "no meter beats a false 100%" (`antigravity.go:477-482`) should be stated in §8.1 (skip rather than synthesize 100%).
- A **unit normalization table** for every source (0..100 percent vs 0..1 fraction vs `remaining_fraction`; reset in seconds vs ms vs RFC3339; epoch = none). Evidence of the bug class avoided: `claude_usage.go:27-37` vs `daemon/stream.go:322-333` vs `codex.go:65-74` vs `antigravity.go:501-510`.

**§8.2 Merge rules.** Add two rules zoes proves are necessary:
- *A window whose `resets_at` has passed is absent, never "100% used".* `usage.go:141-153`, tests `pick_test.go:144-152,236-244`.
- *A probe result must not overwrite a stream report that arrived for the same window while the probe was in flight; and a probe failure must not mark stale if a stream already refreshed that window.* `claude_usage.go:161-176`; tests `:77-102`, `stream_test.go:126-139`.
- *An update is bound to the login that produced it; a login/identity change drops in-flight results.* `claude_usage.go:184-205`, tests `claude_usage_test.go:104-161,192-206`.

**§8.3 Pace.** zoes has no pace (we're ahead), but its **near-limit marks 85% session / 95% week** are a tested policy for a consumer we have (`pick.go:36-48`; test `pick_test.go:208-235`). State in §8.3 that `Warn=0.80 / Critical=0.95` is the display level and that any future auto-switch should reuse the same thresholds rather than inventing 85/95. Conversely zoes ships **75/90** on iOS vs **80/100** on desktop (`AccountPanel.swift:124`, `accounts.rs:326-331`) — a shipped inconsistency to avoid: one threshold table in `usage_view.rs`, used by every surface.

**§12.2 RPCs — consent must not be forwardable.** Our table marks `GetUsageSettings / SetUsageSettings` as forwardable. zoes stores the opt-in **per machine** and has a dedicated test that another machine's store is off (`accounts_test.go:452-460`, desktop `accounts.rs:758-772`), and the reporter is gated by the local flag on every write (`claude_usage.go:186-190`). Change §12.2 to *read* forwardable but **writes per-device** (or require a local-confirm), because a phone flipping `access[provider]` on a Mac would silently grant filesystem access there.

**§13.1 States.** Add the two states zoes renders and we don't: "Showing last known usage" (`usage.rs:56`), "No limits reported yet" (`:57`), and the relative freshness label "Usage checked N min ago" (`accounts.rs:440-447`). Also the `Limited` tag / "back 14:05" only-while-full rule (`accounts.rs:393,417-427`) and the "Usage returns after its next session" explanation for an expired token (`accounts.rs:412`).

**§6.1 Triggers and probe scheduling.** Adopt zoes' exact cadence policy into §6.1/§8: steady 4 min (`usage.go:37-38`), manual 1 min floor (`claude_usage.go:139-141`), exponential failure backoff 5 min→…→1 h (`:101-105`), **no polling while the app has no visible window** (`desktop/.../accounts.rs:492-503`), single in-flight probe with a bounded queue wait that does not shorten the probe deadline (`:113-124`, test `:208-231`), and a provider floor from probe *start* (`antigravity.go:341-347`). Our spec only says "5-minute probe" and "hourly timer".

**§5.1 Claude roots / §10 import validation — path safety.** Zoes resolves symlinks before accepting a transcript path and retries the cwd encoding resolved (`claude/projects.go:25-62`). Add to §5.1 and §10.2: roots and imported records' paths are canonicalized and containment-checked before any read; an import file cannot point at an arbitrary path.

**§5.4/§5.6/§8 "provider CLI too old / not installed".** Antigravity is only readable above `1.1.11` with a version gate cached by binary mtime, and older versions *consume a model turn* when asked for `/usage` (`antigravity.go:25-42,278-311,328-334`; message `agyOldNote`). Add a "probe unsupported: CLI older than X" state with remediation copy to §13.1 and a `message` on the limit-probe result, and require a capability/version check before any CLI-driven probe.

**§15 Testing — determinism.** Our §15 has no clock abstraction for probes. Add: *time is injected (clock trait) so probe cadence, failure backoff, debounce, retention cutoff, DST and the loading protocol are tested deterministically*, as zoes does with `synctest` (`claude_usage_test.go:31-75,166-190,208-231`). Also copy the "fake agent refuses the probe unless the safety flags are present" guard (`e2e/fakeclaude/chat.go:140-142`) and one scripted e2e per consent/revocation/attribution path (`e2e/sandbox_usage_test.go:25-88`).

**§16 Risks.** Add the known pitfall: *"plan-usage endpoint is undocumented and breaks without notice"* (`docs/orchestrators/product/01-feature-matrix.md:334`; mitigated by zoes' later CLI probe and by our `status/message` + stale last-good rule). Add a row: *"provider CLI version gates / a probe that takes a model turn"* with reference `antigravity.go:41-42,477-482`.

**§13.4 Mobile / §9.3 multi-device — TTL fetch pattern.** zoes' phone path is `account.list` with an 8-min TTL, a ≤5 s wait, and the actual read **outliving the request** so a slow one populates the next call (`workspace/accounts.go:52-85`, `wsserver/workspace.go:60-61`). Our §12.2 loading protocol covers provisional/await, but add: *a `provisional` call may kick a detached scan whose result serves the next caller* (so a phone doesn't trigger or wait on a scan).

### (b) What our spec already covers better

- Cost + pricing provenance (zoes has **none**: no price table, no dollars for model spend, no per-category cost).
- A durable, deduped ledger with `ON CONFLICT` merge policies, resumable offsets + guard hash, retention, coverage claims (§4.3, §6). zoes keeps usage in memory only (`accounts.go:173-174`).
- Per-record `reported vs priced vs unpriced` quality, cache savings, fast tier, price overrides/aliases, LiteLLM seed (§11).
- Import/export file format + idempotent import + import folder (§10). zoes: none.
- Multi-device merge by source fingerprint (§9.3); zoes only fans out per host per account list (`accounts.rs:528-537`) and merges nothing.
- Subagent spend as first-class records (§5.1) — zoes explicitly ignores subagent usage (`claude/transcript.go:236-238`, `subagents.go:34-42`).
- Attribution from session→chat/project (§9), plugin API (§14), DST-aware bucketing, contract versioning (§4.4), budgeted scanning (§6.4).
- Pace and level semantics (§8.3) — zoes has neither.

### (c) Pitfalls zoes hit (from comments, tests, CHANGELOG) to guard against

1. **Opt-in came late and probed the user's CLI without consent**: CHANGELOG `:6` "Claude usage is opt-in, and sessions keep working at a limit (#1127)"; the tests around it (`accounts_test.go:452-480`, `claude_usage_test.go:233-252`) exist because probing a login you don't own leaked another account's usage. → our §12.1 consent must cover *limit probes*, not only log reads.
2. **Expired credential looked like zero usage**: CHANGELOG `:698` "Accounts whose token expired say so instead of showing blank usage (#323)" → `codex.go:39-41`, `accounts.rs:412`, stale tag `:396`.
3. **Stale/disconnected reads flashing blank**: CHANGELOG `:817` "Account moves no longer freeze a chat or bounce to a limited account (#233)", `:761`, `:996`; `accounts_test.go:267-292`. → keep last good + explicit stale, never render "0%".
4. **Popup clipped inside the pane**: CHANGELOG `:189` (#918) — a UI detail for our provider-card footers/rail ring.
5. **Cross-surface threshold drift** 75/90 (iOS) vs 80/100 (desktop) (`AccountPanel.swift:124` vs `accounts.rs:326-331`) — one table.
6. **Undocumented endpoint** risk already recorded in zoes' own product docs (`01-feature-matrix.md:334`).
7. **An old CLI probe consumes a model turn** (`antigravity.go:41-42`) — version-gate any CLI probe before running it, and latch a bad binary (`:404-416`).
8. **Chrome-less accounts get no usage**: `ClaudeUsageEnv` + `canReportClaudeUsage` (`daemon.go:208-225`) exist because a shell-exported token made the wrong account look signed in — the equivalent for us is a limit window attributed to the wrong Zeron account/chat.

---

## Spec changes to consider (prioritized, max 15)

| # | § | Change | Why | Evidence | Effort |
|---|---|---|---|---|---|
| 1 | §7.2, §8.1 | Add a **CLI control-request probe** for Claude windows (`claude -p --output-format stream-json` → `control_request get_usage`, hooks off, no session persistence) with per-account env isolation; keep HTTP as fallback. | No OAuth refresh in Zeron, no token spend, works with the CLI's own login, and zoes abandoned the HTTP endpoint; also exposes model-scoped + extra-usage windows. | `catalog.go:44-46,126-160,156`; `claude_usage.go:74-81`; `docs/designs/2026-10-13-accounts.md:28` | M |
| 2 | §8.1, §7.2 | Add a **unit normalization table** (percent 0..100 vs fraction 0..1 vs remaining fraction; reset seconds/ms/RFC3339; epoch = none) and normalize at the parser, asserted in tests. | zoes had to convert four different source encodings; the same window appears as both 0..1 and 0..100 inside Claude alone. | `stream.go:322-333`; `claude_usage.go:27-37`; `codex.go:65-74`; `antigravity.go:501-510` | S |
| 3 | §8.2 | Add: **a window whose `resets_at` has passed is omitted**, and `full`/`limited` ignore it. | zoes' stale "100% used" after reset bug class; tested on both paths. | `usage.go:141-153`; `backup.go:69-71`; `pick_test.go:144-152,236-244` | S |
| 4 | §8.2 | Add: **a probe result merges under any stream report that arrived for the same window mid-probe**, and a probe failure doesn't mark stale if a stream refreshed that window. | "A stream can replace just one window while the CLI is answering." | `claude_usage.go:161-176`; tests `:77-102`; `stream_test.go:126-139` | M |
| 5 | §8.2 | Add: **updates are bound to the login identity** (account id + email + org + credential identity); a change drops in-flight results; a sandbox login is never probed. | Four regression tests exist for unrelated logins poisoning usage. | `claude_usage.go:184-205`; `daemon.go:208-225`; tests `claude_usage_test.go:104-161,192-206,233-252` | M |
| 6 | §8.1 | Model **per-model weekly windows** (general `model_scoped[]`, not just `seven_day_<model>`) and **extra usage/credits** (`extra_usage{is_enabled,used_credits,monthly_limit,utilization}` → `ExtraAvailable`). | Windows users see and act on; also required to compute `ModelFull`-style decisions later. | `claude_usage.go:12-72`; `account_chip/usage.rs:104-107` | M |
| 7 | §6.1, §8 | Specify the probe cadence policy: steady 4 min, manual floor 1 min, failure backoff 5 m→1 h, **no polling while no window is visible**, single in-flight probe with a queue wait excluded from the probe deadline, provider floor from probe start. | Our spec has only "5-minute probe" and an hourly timer; these are the rules that make probing cheap and fair — all currently tested in zoes. | `usage.go:37-38,144-147`; `claude_usage.go:101-124,150`; `accounts.rs:17,19,492-503`; `antigravity.go:341-347` | M |
| 8 | §12.2, §12.1 | Make **usage settings/consent writes per-device (not forwardable)**; only reads forward; state that consent is stored per profile/machine. | A phone flipping `access[provider]` would grant another machine's filesystem access; zoes tests machine-local consent. | `accounts_test.go:452-460`; `desktop/.../accounts.rs:758-772`; `claude_usage.go:186-190` | S |
| 9 | §13.1 | Add the limit states zoes renders: "Showing last known usage", "No limits reported yet", "Usage checked N min ago", `Limited` / "back 14:05" only while full, "Usage returns after its next session" for expired credentials, and a "probe unsupported: CLI older than X" state with remediation. | These are the exact states CHANGELOG #323/#698 added after blank/stale confusion; the CLI-version state is an antigravity necessity. | `account_chip/usage.rs:51-58`; `accounts.rs:393-447`; `antigravity.go:41-42` | M |
| 10 | §8.3, §13.1 | One **shared threshold table** for levels/pace, and document zoes' 85/95 "near limit" marks as the policy any future auto-switch should reuse. | zoes shipped 75/90 on iOS vs 80/100 on desktop; its switch policy uses a third pair. | `AccountPanel.swift:124`; `accounts.rs:326-331`; `pick.go:36-48` | S |
| 11 | §5.1, §10.2 | Require **symlink-resolved containment checks** for every root and every path an import file names; retry Claude's cwd encoding resolved. | zoes added `InProjects` specifically so "a saved path can't make pocketd read any file". | `claude/projects.go:25-62` | S |
| 12 | §15 | Inject a **clock** so cadence, backoff, debounce, retention cutoff, DST and the loading protocol are deterministic; copy the "fake agent refuses the probe unless the safety flags are present" guard and one e2e per consent/revocation/attribution path. | zoes' `synctest` tests pin exact probe counts over 60+ minutes; its fake CLI enforces `--no-session-persistence --strict-mcp-config`. | `claude_usage_test.go:31-75,166-190,208-231`; `e2e/fakeclaude/chat.go:140-142`; `e2e/sandbox_usage_test.go:25-88` | M |
| 13 | §5.1 | State explicitly that Claude **repeats assistant lines** (stream + replayed copies) and that subagent (`isSidechain`) lines live in `subagents/agent-*.jsonl`; keep subagent spend in the ledger and `Merge::Max` on `message.id:requestId`. | zoes' fake CLI writes the assistant message twice; sidechain filtering is why zoes never counts subagent spend (our spec fixes that). | `e2e/fakeclaude/chat.go:329-334`; `claude/transcript.go:236-238`, `subagents.go:34-42` | S |
| 14 | §16 | Add risks: undocumented provider endpoint (breaks without notice) and CLI-probe version gate / a probe that can consume a model turn; require a version+caps check and a latched "unsupported" outcome. | zoes' own product doc lists the endpoint risk; antigravity's gate exists because old versions sent `/usage` to the model. | `docs/orchestrators/product/01-feature-matrix.md:334`; `antigravity.go:41-42,278-311,477-482` | S |
| 15 | §12.2, §13.4 | Let a `provisional`/TTL call **kick a detached scan whose result serves the next caller** (8-min TTL, ≤5 s wait, read outlives the request). | This is how zoes keeps a phone's `account.list` fast without losing slow fetches. | `workspace/accounts.go:52-85`; `wsserver/workspace.go:60-61` | S |