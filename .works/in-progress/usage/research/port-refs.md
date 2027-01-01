# Nguồn port cho từng task

[← README](../README.md) · [plan](../plan.md)

Đưa dòng tương ứng vào prompt khi giao task. Đường dẫn tính từ `~/Workspace/Personal/orchestration-tools`; agent đọc bằng đường dẫn tuyệt đối. Số dòng lấy tại thời điểm khảo sát (reina và t3code ngày 09/12/2026, zoes ngày 01/01/2027), nên tìm theo symbol nếu lệch.

- **R** = `reina-zeron/zeron`
- **T** = `t3code`
- **Z** = `zoes/packages/pocketd/internal`
- **ZD** = `zoes/packages/desktop/crates/pocket/src`

Lịch sử token/cost học theo T, cách chia module Rust/Luau theo R, luật hạn mức theo Z.

| Task | Tham chiếu |
|---|---|
| T0.1 | R `crates/proto/src/usage.rs`; T `packages/contracts/src/usage.ts` (contract version, source identity, pricing info) |
| T0.2 | T `apps/server/src/usage/usageAggregation.ts:161-233` (luật merge); T `packages/provider-core/src/server/usage.ts:14-147` (record và interface reader); clock: Z `accounts/claude_usage_test.go:31-75,166-190,208-231` (synctest) |
| T1.1 | R `crates/engine/src/usage.rs:354-410,576-583`; T `apps/server/src/provider/Drivers/claudeUsage.ts` (cache 1h, advisor, key, `selectFields`); test R `usage.rs:729-756` |
| T1.2 | R `crates/engine/src/usage.rs:412-495`; T `apps/server/src/provider/Drivers/codexUsage.ts` (fork `196-232`, request ledger `333-345`, rewind/reset `395-470`, state `145-186`) |
| T1.3 | T `packages/provider-pi/src/server/usage.ts` |
| T1.4 | T `apps/server/src/usage/usageTranscriptReader.ts` (guard `20-58`, walk `88-147`, resume `300-330`); R `crates/engine/src/usage.rs:134-227`; path safety Z `claude/projects.go:25-62` |
| T1.5 | T `apps/server/src/usage/usagePricing.ts` (tier, speed, alias, `priceUsage`); T `UsageService.ts:300-375` (fetch, refetch sớm); R `crates/engine/src/model_prices.rs` |
| T1.6 | R `crates/engine/src/usage.rs:94-125,604-706` |
| T1.7 | T `packages/shared/src/usageFormat.ts`; R `crates/proto/src/usage.rs:88-252` |
| T1.8 | R `crates/engine/src/rpc.rs:6144-6174`; T `apps/server/src/usage/UsageService.ts:955-975,1219-1236` (provisional/await) |
| T1.9a–c | R `apps/zgx/ui/screens/settings/usage.luau`, `apps/zgx/src/usage.rs`; T `apps/web/src/components/usage/UsagePage.tsx`, `packages/client-runtime/src/state/usageProgress.ts` |
| T1.10 | R `apps/zgx/ui/screens/settings/usage.luau:317-372`; T `docs/user/usage.md` (custom model prices) |
| T2.1 | Z `accounts/claude_usage.go:12-72` (model_scoped, extra_usage), Z `daemon/stream.go:318-342` (0..1, giây), Z `accounts/codex.go:57-74`, Z `accounts/antigravity.go:442-510`; T `apps/server/src/provider/claudeUsageLimits.ts:22-79`, `codexUsageLimits.ts:39-98` |
| T2.2 | T `claudeUsageLimits.ts:167-184`; Z `daemon/stream.go:391-407` |
| T2.4 | Z `accounts/usage.go:68-73,122-153` (stale, `open()`), Z `accounts/claude_usage.go:158-206` (tranh chấp, Reporter gắn login); test Z `claude_usage_test.go:77-161,192-252`; T `packages/provider-core/src/server/usageLimits.ts:13-146` |
| T2.5 | R `crates/proto/src/account_usage.rs:113-279`; T `packages/shared/src/usageLimits.ts:777-808` |
| T2.6 | R `apps/zgx/ui/screens/shell/rail_usage.luau`; T `apps/web/src/components/usage/UsageLimits.tsx`; ZD `chat/composer/account_chip/usage.rs`, ZD `accounts.rs:312-447` (trạng thái, đếm ngược, thẻ) |
| T2.7 | Z `catalog/catalog.go:40-50,124-160`; Z `accounts/claude_usage.go:74-81`; `zoes/packages/pocketd/e2e/fakeclaude/chat.go:140-149` |
| T2.8 | Z `accounts/usage.go:37-38,82-113`; Z `accounts/claude_usage.go:101-124,139-150`; ZD `accounts.rs:17-19,492-503` |
| T3.1 | Zeron: `remember_harness_session` trong `crates/engine/src/sessions.rs`; `crates/harness/src/pi/sessions.rs` (map `zeron-sessions`) |
| T3.5 | Zeron: mẫu marker trong `crates/engine/src/local_import.rs` |
| T3.7 | T `packages/provider-opencode/src/server/usage.ts` |
| T3.8 | R `crates/engine/src/usage.rs:497-602`; T `packages/provider-grok/src/server/usage.ts` |
| T3.9 | T `packages/shared/src/usageMerge.ts:112-286` |

Báo cáo gốc: [reina-zeron](reina-zeron.md) · [t3code](t3code.md) · [zoes](zoes.md) · [plugin của Zeron](zeron-plugins.md) · [dữ liệu của Zeron](zeron-data-sources.md).
