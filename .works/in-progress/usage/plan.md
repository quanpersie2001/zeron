# Kế hoạch

[← README](README.md) · Thiết kế: [spec.md](spec.md) · Nguồn port: [research/port-refs.md](research/port-refs.md)

Sáu chặng. **Bản phát hành đầu (MVP) là P0 + P1 + P2, chưa gồm T2.7:** có Cost, Tokens, Limits cho Claude Code, Codex và pi, lịch sử 92 ngày, pace, hạn mức cập nhật trực tiếp. P3 là bản thứ hai. P4 và P5 làm khi có nhu cầu.

Mỗi task đủ nhỏ cho một luồng làm việc trong worktree riêng. Cột "Cần trước" ghi task phải xong trước.

## P0. Nền tảng (làm tuần tự)

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| T0.1 | Kiểu dữ liệu trao đổi và version contract (spec §4.4), bất biến `UsageTokens` và các helper. File `crates/proto/src/usage.rs` | | Serde round-trip, thiếu trường thì dùng giá trị mặc định, test bất biến (reasoning nằm trong output, input tách kênh) |
| T0.2 | Crate `crates/usage`: store (schema §4.3, migration, upsert/merge, retention §6.3), trait reader (§5), `DedupeKey`, trait `Clock` | | Test: upsert Max/Min/Exact đúng từng kênh, bản đầu giữ `ts/model/session`, xoá theo retention, mở lại DB đúng version |
| T0.3 | Script làm sạch fixture: chép log thật của Claude/Codex/pi, thay mọi trường text bằng "…", hash id cho nhất quán, giữ trường usage, timestamp, thứ tự dòng | | Sinh được bộ fixture cho T1.1–T1.3 từ máy của bạn. `rg` trên fixture không còn chữ nào của nội dung hội thoại |

## P1. Lịch sử token và chi phí

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| T1.1 | Reader Claude (§5.1) | T0.2, T0.3 | Fixture có dòng stream lặp, advisor, subagent, fork/resume: số khớp đếm tay, lệch 0 token |
| T1.2 | Reader Codex (§5.2) | T0.2, T0.3 | Fixture có bộ đếm cộng dồn lặp, reset, bản sao do fork, resume: không đếm hai lần |
| T1.3 | Reader pi (§5.3) | T0.2, T0.3 | Lấy cost từ log. Bản sao trong file fork được khử trùng lặp |
| T1.4 | Scanner: duyệt thư mục, đọc tiếp từ offset kèm hash bảo vệ, xử lý file mất, single-flight, thread pool, kiểm tra đường dẫn (§6, §5.1) | T0.2 | Đọc từng khúc rồi đọc tiếp cho kết quả bằng đọc một lần. Quét lại là no-op. File bị ghi lại thì phát hiện, không đếm hai lần. Symlink ra ngoài root bị chặn |
| T1.5 | Giá: parse LiteLLM, cache, bảng có sẵn và script sinh, giá tự đặt, alias, tier, tính cost cho bản ghi (§11) | T0.1 | Test tier theo từng request, fallback giá cache, scale theo cost provider báo, tên chung như `opus` không bị định giá |
| T1.6 | Truy vấn: gom theo khung 15 phút UTC, chia ngày/giờ theo múi IANA (`chrono-tz`), tính cost lúc truy vấn, thông tin nguồn và giá (§4.4) | T0.2, T1.5 | Test đổi giờ mùa hè ở New York và Berlin, múi giờ Kolkata, khung 24h qua nửa đêm. 90 ngày với 1 triệu bản ghi chạy ≤ 150 ms |
| T1.7 | `usage_view.rs`: tổng hợp, định dạng, chất lượng số cost, bảng ngưỡng dùng chung | T0.1 | Test định dạng: `999,999 → 1M`, phần trăm không hiện 0%/100% sai, USD hiện `<$0.01` |
| T1.8 | `UsageService` trong engine: prefs và quyền đọc (§12.1), các RPC (§12.2; `SetUsageSettings` không gọi từ máy khác được), các lúc kích hoạt quét (§6.1), giao thức provisional/await | T1.4, T1.6 | Test tích hợp với mock harness. `GetUsageSummary` gọi từ máy khác được. Quét lần đầu chờ 30 s sau khi khởi động |
| T1.9a | Route `/usage`, mục sidebar, `mod+U`, khung trang và header; bridge `apps/zgx/src/usage.rs` | T1.7 | Chạy được trên dữ liệu giả, nhớ tab và khung đã chọn |
| T1.9b | Nội dung Cost/Tokens: con số chính, từng provider, biểu đồ, thanh tỉ trọng, bảng chi tiết | T1.9a | Test Luau cho định dạng và sắp xếp |
| T1.9c | Thẻ xin quyền, trạng thái loading/provisional/rỗng, thông báo nguồn | T1.9a | Đủ các trạng thái trong [product.md](product.md) |
| T1.10 | Trang Settings → Usage (retention, quyền đọc, trạng thái giá, chỉnh giá riêng) | T1.8 | Đổi quyền thì quét lại đúng nguồn |
| T1.11 | Bench hiệu năng với dữ liệu tổng hợp, kiểm ngân sách §6.4 | T1.4 | Chạy nightly. Vượt ngân sách thì báo đỏ |

**P1 xong khi:**

- Máy mới cài, đã có log Claude/Codex/pi: sau khi cho phép, tổng 90 ngày đúng.
- Số trên fixture khớp đếm tay, lệch 0 token.
- Quét lại là no-op.
- Đạt ngân sách §6.4.

## P2. Hạn mức gói (chạy song song với P1 được)

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| T2.1 | `AgentUsageWindow` thêm `id/kind/window_minutes`, thêm `AgentExtraUsage`, window theo model, bảng quy đổi đơn vị (§8.1) | | Mỗi dòng của bảng quy đổi có một test. Bucket bị tắt không sinh window |
| T2.2 | Claude `rate_limit_event` → `PlanUsage` (§7.2) | T2.1 | `RateLimitInfo` có `resetsAt` và `utilization`. Cập nhật từng phần theo `id` |
| T2.3 | Codex `account/rateLimits/updated` → `PlanUsage` | T2.1 | Primary/secondary map đúng theo độ dài window |
| T2.4 | `record_plan_usage` cho mọi harness: giữ số tốt gần nhất, bỏ bản cũ hơn, bỏ window đã reset, tranh chấp probe/stream, gắn với login (§8.2) | T2.1 | Có đủ test hồi quy đặt tên trong §15 |
| T2.5 | Pace, mức cảnh báo, bảng ngưỡng dùng chung (§8.3) | T2.1 | Test pace ba trạng thái, "hết sau…", window không có độ dài thì không có pace |
| T2.6 | Tab Limits (đủ trạng thái), dòng pace trên thẻ provider, vòng trên rail (tuỳ chọn) | T2.5 | Đủ bảng trạng thái trong [product.md](product.md#tab-limits) |
| T2.7 | *(tuỳ chọn)* Probe Claude qua CLI `get_usage`: cô lập env, kiểm version, test fake CLI chặn khi thiếu cờ an toàn (§8.4) | T2.1 | Không gửi prompt. CLI không hỗ trợ thì ghi nhận "unsupported" và không hỏi lại |
| T2.8 | Lịch probe: chỉ chạy khi có cửa sổ đang mở, lùi dần khi lỗi, single-flight có thời gian chờ hàng đợi riêng, probe sau mỗi turn (§8.4), chạy trên clock inject | T2.4 | Test đếm đúng số probe theo thời gian (59 s / 60 s / lùi dần 5→60 phút, huỷ không tính là lỗi) |

**P2 xong khi:**

- Hạn mức cập nhật trong lúc turn đang chạy.
- Mọi window có độ dài đều có pace.
- Window đã reset không bao giờ hiện.
- Không probe khi không có cửa sổ nào mở.

## P3. Chia theo chat/project, import/export, thêm nguồn, nhiều máy

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| T3.1 | `session_link`: gắn trực tiếp ở `remember_harness_session`, backfill từ registry, journal, map của pi (§9.1) | T1.8 | Chat đã resume/fork nhiều lần vẫn gom đủ các session id |
| T3.2 | Nhóm theo project/chat trong truy vấn và UI (§9.2) | T3.1 | Chuyển chat sang project khác thì usage đi theo. Chat đã xoá hiện "Chat đã xoá" |
| T3.3a–e | Mở rộng `AgentEvent::Usage` (§7.1), mỗi harness một task: Claude, Codex, pi, OpenCode, ACP/Cursor/Muse | | Chỉ thêm trường. Rà lại các chỗ đang dùng `Usage` vì nghĩa của input thay đổi |
| T3.4 | Ghi trực tiếp cho zeron-live (§5.6) | T3.3* | Chỉ cho các harness trong danh sách cố định. Harness có reader log gốc không bao giờ bị đếm hai lần |
| T3.5 | File export/import, RPC, nút trong settings (§10) | T1.8 | Import hai lần thì `inserted = 0`. Export rồi import ở máy khác ra đúng tổng |
| T3.6 | Nguồn "Import folder" (§5.7) | T1.4 | Kiểm tra đường dẫn như root gốc. Gỡ thư mục thì hỏi giữ hay xoá bản ghi |
| T3.7 | Reader OpenCode (§5.4) | T0.2 | Mở DB chỉ đọc khi OpenCode đang chạy vẫn ổn. `cost == 0` xử lý đúng |
| T3.8 | Reader Grok (§5.5) | T0.2 | Chia cost theo tỉ lệ token. Khoá có timestamp |
| T3.9 | Gộp nhiều máy trong `usage_view.rs`, bộ lọc thiết bị (§9.3) | T1.7, T1.9a | Hai máy cùng đọc một thư mục không đếm hai lần. Khác version thì báo rõ |

**P3 xong khi:**

- Mọi chat Zeron có usage hiện dưới đúng project.
- Export ở máy này rồi import ở máy khác ra đúng tổng. Import hai lần không đổi gì.
- Hai máy dùng chung thư mục log không đếm hai lần.

## P4. Plugin

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| T4.1 | Op `usage_summary` và `AgentHost::usage_summary` (§14) | T1.8 | Dùng quyền `usage.read`, có tham số `device` |
| T4.2 | Sự kiện `usage.recorded` | T1.4, T3.1 | Gộp theo chat sau mỗi lần quét |
| T4.3 | SDK, tài liệu plugin, một plugin dev mẫu | T4.1 | Plugin mẫu vẽ được biểu đồ 7 ngày |

## P5. Mobile

Khảo sát app mobile trước (Swift/Kotlin, cách viết màn hình), rồi mới ước lượng.

| # | Việc | Cần trước |
|---|---|---|
| T5.1 | `crates/mobile/src/client_ffi/usage.rs` dùng `usage_view` | T1.7, T3.9 |
| T5.2 | Màn hình Cost/Tokens/Limits | T5.1 |

## Thứ tự song song

```
T0.1 ─┬─ T1.5 ─┐              ┌─ T1.9a ─┬─ T1.9b
      └─ T1.7 ─┼──────────────┤         └─ T1.9c ─ T1.10
T0.2 ─┬─ T1.4 ─┤              └─ (T3.9)
T0.3 ─┼─ T1.1  ├─ T1.6 ─┐
      ├─ T1.2  │        ├─ T1.8 ─┬─ T3.1 ─ T3.2
      └─ T1.3 ─┘        │        ├─ T3.5, T3.6
                        │        └─ T4.1 …
T2.1 ─┬─ T2.2, T2.3, T2.5 ─ T2.6          (P2 độc lập với P1, chạy ngay từ đầu)
      ├─ T2.4 ─ T2.8
      └─ T2.7 (tuỳ chọn)
T3.3a–e (độc lập, làm lúc nào cũng được) ─ T3.4
```

## Khối lượng

Code theo bảng trên. Test và fixture ước khoảng 70% code.

| Chặng | Số task | Code | Test/fixture | Tổng diff | 1 người làm tay | Chạy bằng agent |
|---|---|---|---|---|---|---|
| P0 | 3 | ~1,05k | ~0,6k | ~1,7k | 2–3 ngày | ~0,5 ngày |
| P1 | 13 | ~4,6k | ~3k | ~7,6k | 8–10 ngày | 2–3 ngày |
| P2 | 8 | ~1,9k | ~1,2k | ~3,1k | 4–5 ngày | 1–1,5 ngày (song song P1) |
| P3 | 13 | ~2,7k | ~2k | ~4,7k | 7–9 ngày | 2–3 ngày |
| P4 | 3 | ~0,5k | ~0,3k | ~0,8k | 1,5 ngày | 0,5 ngày |
| P5 | 2 | chưa ước | | | | |
| **P0–P4** | **40** | **~10,7k** | **~7,1k** | **~18k** (15–22k) | **5–7 tuần** | **1,5–2,5 tuần** |
| **MVP (P0–P2, bỏ T2.7)** | **~23** | **~7,3k** | **~4,8k** | **~10–12k** | **~3 tuần** | **~1 tuần** |

**Đối chiếu:** reina-zeron làm một phần hẹp hơn (P1 và một phần P2, 3 provider) với khoảng 3,6k dòng. t3code có khoảng 24k dòng code cộng 20k dòng test vì làm 8 provider, quota hub, WSL.

**Cột "chạy bằng agent":** một vòng task (làm, review chéo, sửa, cherry-pick) mất khoảng 2–3 giờ. Đường găng của MVP là T0.2 → T1.4 → T1.6 → T1.8 → T1.9a → T1.9b, khoảng 6 vòng. Điểm nghẽn thật là kiểm tra tay: chạy app, so số với log thật, chỉnh UI.

**Dễ trễ nhất:**

1. T1.9a–c, UI Luau (±50%).
2. T1.8, vì `rpc.rs` và `sessions.rs` là file lớn, thay đổi liên tục, nên cần merge sớm.
3. T1.2, bộ đếm Codex: sai thì số sai mà không ai thấy.
4. T0.3, fixture: cần log thật của bạn, làm sạch ngay trên máy.

## Cách làm

- **Giao việc:** Devin `swe-2-1-medium` (Full access), mỗi task một worktree. Chia nhỏ để chạy song song: làm nền tảng trước (P0), rồi mới chia nhánh. Prompt giao việc gồm đường dẫn spec, section liên quan, và dòng tương ứng trong [port-refs.md](research/port-refs.md).
- **Review:** Claude Opus 5.5 và GPT 6.1 Sol (qua Pi) review chéo, gộp các điểm trùng nhau, sửa rồi commit.
- **Tích hợp:** cherry-pick vào `master` của fork, không merge. Không mở PR lên upstream.
- **Build và test:** mỗi lúc chỉ một lệnh cargo/zgx, qua `~/.cache/zeron-build/one.sh`.
- **Commit và PR:** không ghi trailer Claude hay dòng "Generated with".
- **Fixture:** chỉ tạo trên máy bằng T0.3, không đưa nội dung hội thoại vào repo.

## Kiểm tra tay, với dữ liệu thật

- So tổng 30 ngày của Claude và Codex với một công cụ đếm độc lập trên cùng thư mục log: phải khớp token.
- Chạy một turn trong Zeron, xem trang Usage cập nhật trong vòng 10 giây.
- Tắt app giữa lúc đang quét lần đầu rồi mở lại: không đếm hai lần.
- Xoá một file log đã quét: tổng không đổi.
- Chạm hạn mức 5 giờ (hoặc giả lập): tab Limits hiện `Limited`, sau giờ reset thì window biến mất.
- Hai máy cùng mở: chọn "tất cả thiết bị", tổng bằng tổng từng máy (P3).

## Khi review, hỏi ba câu

1. Có đường nào làm một bản ghi bị đếm hai lần không: quét lại, fork, import, live cộng với native, hai máy?
2. Có chỗ nào đọc file ngoài root đã được cho phép, hoặc đọc nội dung hội thoại không?
3. Có con số nào hiện ra mà không nói rõ nguồn hoặc độ đầy đủ không: ước tính, thiếu giá, số cũ, máy offline?
