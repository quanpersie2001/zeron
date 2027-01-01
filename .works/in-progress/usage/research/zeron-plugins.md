# Khảo sát: hệ plugin của Zeron làm được gì cho usage

> Báo cáo khảo sát gốc, do chat con Pi `deepseek/deepseek-flash` viết ngày 09/12/2026, chỉ đọc code. [← README](../README.md)
> Các kết luận then chốt đã được kiểm lại bằng tay. Số dòng là tại thời điểm khảo sát và có thể đã lệch: tìm theo tên symbol.

# Deep-dive: can Zeron's "usage" feature be a plugin?

Read-only investigation. All citations are `path:line`.

---

## 1. Plugin anatomy

**Folder + manifest.** A plugin is `<data>/plugins/<id>/` with `zeron-plugin.json`, `init.luau` (manifest `entry`), an optional `service.luau`, and a copy of the SDK `zeron.luau` (`ARCHITECTURE.md:171`; SDK source `apps/zgx/plugins-sdk/zeron.luau`, embedded at `crates/engine/src/plugins/scaffold.rs:1`). Manifest parse + fields: `crates/engine/src/plugins/manifest.rs:143-165` (`id, name, version, description, entry, author, permissions, ui, tools, mcp, commands, service, network_hosts, signature`); reserved ids and id rules `manifest.rs:41-66`; known permissions `manifest.rs:7-41`.

**Runtime: Luau everywhere — no wasm, no process-per-plugin.**
- Window half: Luau in `zgx-script` (external git dep, `apps/zgx/Cargo.toml:22`), driven by `apps/zgx/src/plugins/mod.rs` (≈5k lines) with capability grants in `apps/zgx/src/plugins/grants.rs`.
- Headless half: `service.luau` run by the **engine** in `mlua` (`crates/engine/src/plugins/service/vm.rs:1-40`), 64 MB, 2 s work slice, stopped after 5 min idle (docs `apps/zgx/docs/plugins.md:421-425`).
- Optional native MCP program (`mcp` + `native`, `manifest.rs:120-130`).

**Lifecycle:** package parse/verify → `install::install` (`crates/engine/src/plugins/install.rs:269`) → verdict from `status::decide` (`crates/engine/src/plugins/status.rs:535-600`) producing `Status::{On,Off,Pending,Broken}` + asked/allowed diff → immutable snapshot published to the app. Engine handlers: `install.rs` (`InstallPlugin`, `CheckPluginUpdates`, `UpdatePlugin`, `ExportPlugin`, `lifecycle.rs:62-71`).

**Signing/trust:** Ed25519 over canonical JSON + per-file SHA-256 (`crates/engine/src/plugins/signing.rs:18-146`), device key at `<data>/plugin-signing-key` (`signing.rs:15-16,255-298`), key registration/revocation with a 1-hour cache (`crates/engine/src/plugins/keys.rs:210-250,440`). Zeron's own bundled plugins are `Author::Zeron` → allowed at once, no consent (`status.rs:585-590`). Anything outside the sandbox (`native, commands, service, devices, ui.replace, accounts.switch, accounts.pin, models.set, messages.send`) is asked explicitly (`crates/engine/src/plugins/capability.rs:11-21`). Model restated at `docs/plugins.md:694-700`.

---

## 2–3. Capability matrix for a usage feature

### (a) Subscribe to engine events incl. turn completion with token usage

| | verdict | evidence |
|---|---|---|
| turn/chat lifecycle events (`turn.started/finished/errored`, `chat.awaiting_input`, …) | **supported** | `crates/engine/src/plugins/agents.rs:21-40` (EVENTS), `:42-53` (permission per event), dispatch `:1180-1216`; emission from session-status diffs `agents.rs:1395-1490`; docs table `apps/zgx/docs/plugins.md:470-478` |
| token counts on `turn.finished` | **not supported** | payload is `{chat, outcome, by?, reply?, provider?}` only — `agents.rs:1450-1481`. `AgentEvent::Usage{input_tokens,output_tokens}` (`crates/proto/src/agent.rs:1035`) is **dropped**: `crates/doc/src/parts.rs:670` and `crates/engine/src/sessions.rs:6787-6790` treat it as a non-report event; the only usage writes are `PlanUsage`→account cache (`sessions.rs:7309-7323`) and `ContextUsage`→doc meta (`sessions.rs:7325-7330`) |
| plan/rate-limit events | **supported** | `usage.changed / usage.threshold / usage.reset / limit.hit`, computed in `agents.rs:1255-1300` and `agents.rs:474-505`; delivered to windows *and* services (`agents.rs:1180-1216`) |

So: "Claude 5h/weekly limits, Codex limits" is already a plugin primitive. Token/cost-per-turn is not.

### (b) Read chat/turn history from the engine DB

| | verdict | evidence |
|---|---|---|
| session/project list + metadata (title, status, project, device, times, branch, worktree, cwd) | **supported** (`sessions.read`, `files.read`) | `apps/zgx/src/plugins/records.rs:24-77`; `zeron.sessions()/projects()` `zeron.luau:456-460` |
| open chat's messages, role+text only | **supported** (`messages.read`) | `records.rs:100-107`; field list `docs/plugins.md:187` |
| a chat's model/provider | **supported** (`models.read`) | `zeron.chat_model` → `agents.rs:587-595` |
| arbitrary transcripts, other chats' turns, tool calls, per-message metadata, **any** token record | **not supported** | the entire plugin→engine surface is the enumerated `match` in `agents.rs:507-620` (`usage, usage_refresh, accounts, pin_account, pins, switch_account, models, chat_model, set_model, send_message, new_chat, answer, set_default_model` + `listen` at `:1149`). The app registers exactly these actions and nothing generic: `apps/zgx/src/plugins/mod.rs:2636-2684`. No RPC passthrough exists (action list `grants.rs:40`) |

### (c) Read files outside the workspace (`~/.claude`, `~/.codex`)

**Partially — and only through the "outside the sandbox" permissions.**

- There is **no plugin file-content read API**. `files.read` exposes only cwd/path strings (`records.rs:56-66`; `docs/plugins.md:50`).
- `commands` runs any PATH program with **unvalidated args**: `crates/plugin-guard/src/commands.rs:24-49` (`CONTAINED` includes `cat`, `head`, `tail`, `jq`, `grep`; `FULL_CONTROL` is shells/interpreters), execution `commands.rs:104-180` + `crates/engine/src/plugins/service/mod.rs:680-694`. Only `git`/`gh` get argument-level hardening (`commands.rs:210-380`). So `commands: ["cat"]` (worst case, no "full control" warning) reads `~/.claude/projects/**/*.jsonl`.
- `zeron.watch(folders, …)` accepts **any absolute existing folder** with `files.read`, recursive — but yields changed *paths* only, not contents (`service/mod.rs:724-760`; `service/prelude.luau:212-224`).
- A person-chosen absolute folder is available as a setting (`kind: "folder"`, `apps/zgx/src/plugins/settings.rs:13,80`) — the clean way to get `~/.claude` without hardcoding.
- `native` (own binary via manifest `mcp`) can do anything (`capability.rs:11-21`) — heaviest consent.
- Path guard `crates/plugin-guard/src/path.rs:8-40` only validates *package-relative* file names (no `..`, no absolute paths), not user filesystem reads.

### (d) Network calls to provider APIs

**Partially.** `network` + `network.hosts` allowlist with per-address, per-redirect, per-DNS-resolution checks and a hard deny for link-local/metadata/`0.0.0.0` (`crates/plugin-guard/src/net.rs:9-95,120-260`; app side `apps/zgx/src/plugins/network.rs`; docs `:73-95`). `Authorization`/`Cookie` only to named hosts (`docs/plugins.md:90`).

Blocker: **no credentials** (see e), so the authenticated endpoints that produce Claude/Codex plan usage (`https://api.anthropic.com/api/oauth/usage`, `https://chatgpt.com/backend-api/wham/usage` — `crates/engine/src/agent_accounts.rs:49,56`) are unusable from a plugin. Public APIs (model pricing catalogs, status pages) are fine.

### (e) Read stored credentials / OAuth tokens of agent accounts

**Not supported, by design.** "**What it never gets.** No sign-in, token or password" (`docs/plugins.md:462`). `usage_row` deliberately omits identity (`agents.rs:335-362`; email only via `accounts.read`, `:1265`). The engine keeps the refresh path: `accounts.rs` reads `slot.credentials["claudeAiOauth"]` internally (`:4897-4938`).

### (f) Persist its own data

**Supported**, device-local only:
- `zeron.store` — 1 MB JSON at `<data>/plugins/.storage/<id>.json` (`apps/zgx/src/plugins/store.rs:9`).
- `zeron.db` — SQLite, 100 MB, `ATTACH`/`DETACH` and unsafe pragmas denied by an authorizer (`apps/zgx/src/plugins/db.rs:16-70`).
- **Deleted on uninstall** (`crates/engine/src/plugins/mod.rs:52-68` called from `:5766`), kept across updates (`lifecycle.rs:244,326`). No file-write API: exporting means `commands`/`native`, or an MCP tool whose JSON the agent writes.

### (g) Render UI

| | verdict | evidence |
|---|---|---|
| own Settings page (native rows, searchable, badge via `set_status`) | **supported** | manifest `settings` kinds `apps/zgx/src/plugins/settings.rs:13`; drawn by Zeron only (`docs/plugins.md:560-607`) |
| sidebar page (a dashboard) | **supported** | `pages.add` → `surfaces.rs:44-60`; rendered in `apps/zgx/ui/screens/shell/page.luau:436-481` |
| chat panel tab | **supported** | `panel.tabs` → `surfaces.rs:24-42` |
| badge on sidebar rows / chat header / titlebar actions / message | **supported** (`ui.add`) | stable selectors `crates/engine/src/plugins/elements.rs:13-57` (`.session-row`, `#session-header`, `.message`, `.panel-tab`, …); `#titlebar-actions` exists but is *not* stable (`elements.rs:57-75`) |
| charts / custom drawing | **supported** | `ui.canvas` used in bundled Git history graph `apps/zgx/plugins-builtin/git/history.luau:275-300`; `@ds` components `docs/plugins.md:787-817` |
| a real status bar | **not supported** — no such element exists (`elements.rs:13-54`); nearest is `#titlebar-actions`/`#sidebar-actions` |
| `show_visual` / semantic visuals | **not a plugin API** — that's Zeron's MCP tool surface (`crates/mcp`), plugins draw their own nodes instead |

### (h) Expose commands / CLI / MCP tools

- MCP tools for agents: **supported** — manifest `tools`, exposed as `<plugin>__<tool>` (`crates/mcp/src/tools/plugins.rs:22,121,395`).
- Own native MCP server: **supported** (`mcp` + `native`).
- In-app menu commands + keyboard shortcuts: **supported** (`ui.command`, `docs/plugins.md:236-244`).
- New `zeron` CLI subcommands: **not supported** — fixed enum (`crates/cli/src/lib.rs:140-171`: `new/sign/verify/list/export` only).

### (i) Schedule / background service

**Supported.** `service.luau` + `zeron.every(seconds, fn)` with a 30 s floor (`crates/engine/src/plugins/service/prelude.luau:202-205`); the engine starts the service for a timer with no window open, survives app-close, 5-min idle stop (`docs/plugins.md:421-425`). Cross-device call test: `crates/engine/tests/plugin_services.rs:217`.

### (j) Sync data across devices

**Partially.** `devices` gives `zeron.send/on_message/devices` (`docs/plugins.md:249,258`); device-targeted service calls (`zeron.service(device):call`, `docs/plugins.md:418-425`); usage can be read *from another device* per call (`agents.rs:485-520` + `zeron.usage{device}`). But plugin storage is per-device and there is no synced KV (`crates/sync/src/lib.rs:1-20` has no plugin store), and accounts/credentials are device-scoped (`ARCHITECTURE.md:67`) — so a rollup must fan out over devices.

---

## 4. Existing usage-related code in core

| file | what it does | where it surfaces |
|---|---|---|
| `crates/proto/src/plan_usage.rs:5-160` | parses Claude (`:123`), Codex (`:139`), Antigravity (`:22`) plan payloads into `Vec<AgentUsageWindow>` + plan label | consumed by engine probes |
| `crates/engine/src/agent_accounts.rs:4816-5000` | `persist_usage` cache file, `probe_usage` per harness, `claude_usage` from `claudeAiOauth` token, `codex_usage`, cursor | `AgentAccount.usage_windows/plan_label/usage_fetched_at/usage_error` → `AgentsList(forceUsage)` |
| `crates/engine/src/agent_accounts/usage.rs:69,169,230,532,763` | grok / devin / antigravity / copilot / nous probes | same |
| `crates/engine/src/plugins/agents.rs:335-362,507-520,1255-1300` | **already exposes all of the above to plugins** (`usage`, `usage_refresh` paced 5 min, `usage.changed/threshold/reset/limit.hit`) | plugin SDK `zeron.usage` / `zeron.on("usage.changed")` (`apps/zgx/plugins-sdk/zeron.luau:869,943`) |
| app | accounts snapshot → `apps/zgx/src/agents.rs:921-968` | **Settings → Providers** usage bars (`apps/zgx/ui/ds/provider_card.luau:96`), reset banners (`agents.rs:1880-1900`), composer **context** ring (`apps/zgx/ui/ds/context_usage.luau`) |
| `crates/proto/src/cloud.rs:212` | `CloudUsage` (credits) | Settings → Cloud/Billing (`apps/zgx/ui/screens/settings/cloud.luau:125-205`) |
| `edge/vault/src/providers/usage.ts:4-21` | edge/cloud path for claude/codex/antigravity usage with vault-held material (`hasUsage` `:21`) | Cloud devices |
| `edge/src/pr-review-cost.ts:51-229` | per-1M-token pricing table, `estimateLlmCostUsd`, `accumulateReviewUsage` | **server-side only**: PR reviewer spend (`edge/src/pr-reviewer-do.ts:4890`), admin PR list (`edge/src/admin-prs.ts:129`) |
| `docs/context-usage.md:1-38` | context-occupancy normalization per harness; `AgentEvent::ContextUsage` → one atomic `meta.contextUsage` | composer ring; explicitly *not* billing usage |

**What's missing in core (the load-bearing gap):** no persisted per-turn token/cost record anywhere. `AgentEvent::Usage` is produced by every harness (`crates/harness/src/claude/normalize.rs:1262`, `codex/normalize.rs:266`, `acp/mod.rs:4822`, `pi/normalize.rs:91`, `cursor/mod.rs:1046`, `opencode/mod.rs:3397`, `muse/session.rs:620`) and then thrown away (`crates/doc/src/parts.rs:670`, `sessions.rs:6787-6790`). `Session` (`crates/proto/src/entities.rs:430-450`) has no usage field. There is no desktop pricing table (only the edge one above).

---

## 5. Feasibility verdict

### Fits a plugin — no core change needed

- **Provider plan / rate-limit usage, live and historical.** `usage.read` + `usage.changed/usage.reset/limit.hit` + a service sampling every 5 min (`zeron.every(300, usage_refresh)`) into `zeron.db` gives a real time series per account/provider/window. Precedent shipped in-repo: `apps/zgx/plugins-dev/account-rotate` (`usage.read` + `service`, service reads `usage.threshold`).
- **Presentation**: dashboard page (`pages.add`), chat-panel tab, per-row badge, threshold notifications, charts via `ui.canvas`, its own Settings page + `set_status` badge.
- **Multi-device read** via `zeron.usage{device}` / service fan-out.
- **Backfill of `~/.claude`, `~/.codex`, pi logs** — technically possible with `commands` (`cat`/`jq`/`rg` are `CONTAINED`, `commands.rs:31-37`) or `native`, plus `settings.folder` for the root. Caveats: consent friction, and **chat attribution is heuristic** (cwd + timestamps) because the harness session id is not exposed to plugins.
- **Export** — plugin computes JSON, exposes it as an MCP tool (agent/user writes the file) or writes it with `commands`/`native`. There is no plugin file-write or "export my plugin data" API.

### Must be core

- **Per-chat / per-model / per-day token & cost for Zeron's own turns.** Nothing to read: usage events are discarded before storage. A plugin can only guess by tailing harness logs.
- **Durable accounting.** Plugin SQLite dies with the plugin (`plugins/mod.rs:52-68,5766`) — unacceptable as the system of record for a spend report.
- **Pricing** shared with the existing edge table (`edge/src/pr-review-cost.ts:51`) so local and PR-review costs agree.
- **Cross-device totals as a first-class number** (per-device accounts mean per-device collection; a core ledger synced with chats is far simpler than a plugin mesh).
- **Joining usage to chats/turns/models** — needs engine-side session/harness ids.

### Minimal plugin-API extensions that make the plugin approach viable

1. **Persist turn usage.** Handle `AgentEvent::Usage` where `ContextUsage` is already handled — `crates/engine/src/sessions.rs:7325-7330` (and skip-list at `:6787-6790`) — accumulate into doc meta alongside `context_usage` (`crates/doc/src/schema.rs:594-620` pattern) or an engine ledger.
2. **Emit it to plugins.** Attach tokens to `turn.finished` in `crates/engine/src/plugins/agents.rs:1450-1481` using the existing `Raw::with(permission, "field", value)` pattern (`agents.rs:270-300`), e.g. `.with(USAGE_READ, "usage", json!({input, output, cached, model}))`; register any new event in `EVENTS`/`event_needs` (`agents.rs:21-53`), add the permission to `crates/engine/src/plugins/manifest.rs:7-40`, `apps/zgx/src/plugins/grants.rs:165`, consent copy `apps/zgx/ui/screens/plugins/words.luau:241`, docs `docs/plugins.md:38-72`.
3. **Read-only history query.** New op in `Agents::call` (`agents.rs:507-620`, e.g. `"history"`), backed by a new `AgentHost` method (`agents.rs:97-140`) implemented in `crates/engine/src/plugin_agents.rs` (it already reaches `SessionsEngine`, `WorkspaceHost`, `DocHost`); no app-bridge change needed (`apps/zgx/src/plugins/mod.rs:2636-2684` forwards op+args verbatim); add `zeron.usage_history` to the SDK `apps/zgx/plugins-sdk/zeron.luau:869`.
4. **Stable UI anchor for a usage badge** (optional): add e.g. `#titlebar-usage` / a status strip to the templates and register it in `crates/engine/src/plugins/elements.rs:13-57` (both `ELEMENTS` and `STABLE`).

---

## Recommended architecture (core vs plugin)

- **Core (engine + proto), the system of record:** ingest `AgentEvent::Usage` per turn into a durable usage ledger keyed by `chat, project, harness, model, account, day` (`sessions.rs:6787/7325` are the insertion points); keep the existing plan-window probes as the plan part; move/duplicate the price table from `edge/src/pr-review-cost.ts:51` into `crates/proto` so costs are computed once.
- **Core, the query surface:** one new `PluginAgents` op + `AgentHost` method for read-only aggregation (`agents.rs:507`, `plugin_agents.rs`), plus `usage`/`usage.changed` extended with token totals — so plugins never need transcript access.
- **Plugin (ship bundled in `apps/zgx/plugins-builtin/usage`, signed by Zeron so it is allowed without consent per `status.rs:585-590`):** the dashboard page (`pages.add`), a chat-panel "Usage" tab, per-row/day badges, threshold notifications, plan-window history sampling (`zeron.every` + `usage_refresh`), per-model breakdown, and export via an MCP tool. This is exactly the shape of the bundled `git`/`github` plugins.
- **Plugin, optional importer:** a separate opt-in "Usage import" plugin (`commands: ["cat","jq"]` or `native`) that walks `~/.claude/projects`, `~/.codex/sessions`, and pi logs, writes into the core ledger through an `import` op (or its own SQLite if core import isn't built) — keeps the consent-heavy file access out of the bundled plugin.
- **Same-device only by default:** collect per device (accounts are device-scoped, `ARCHITECTURE.md:67`), roll up in the UI by reading each device's ledger through the existing device-addressed call path rather than inventing synced plugin storage.
- **Do not** try to rebuild per-turn token accounting from harness log tailing in a plugin: attribution needs harness session ids and log formats, and the result would be unverifiable and lost on uninstall.

**Verification note:** all claims above are from source reading (no builds or tests run). Line numbers are as of the current working tree.