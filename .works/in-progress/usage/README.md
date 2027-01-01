# Usage: token, chi phí và hạn mức gói

> **Trạng thái:** thiết kế xong, chưa bắt đầu code · **Cập nhật:** 01/01/2027 · **Đối chiếu:** `master` `a4cea49a6` · **Nhánh đích:** `master` của fork

Người dùng xem các agent đã tốn bao nhiêu: token và tiền theo ngày, provider, model, project, chat. Kèm theo đó là mức đã dùng của từng tài khoản so với hạn mức gói (5 giờ, tuần, tháng), có pace và giờ reset.

Lịch sử lấy từ log gốc của agent trên máy (`~/.claude`, `~/.codex`, `~/.pi`). Vì vậy lần đầu mở đã thấy đủ các session còn trên đĩa, kể cả những session chạy ngoài Zeron: **đọc log chính là import**. Ngoài ra có export/import bằng file để chuyển sang máy khác.

| Cần | Đọc |
|---|---|
| Người dùng thấy gì, làm được gì | [product.md](product.md) |
| Thiết kế kỹ thuật: schema, reader, scanner, giá, hạn mức, RPC, UI, test | [spec.md](spec.md) (tiếng Anh, để giao thẳng cho agent) |
| Làm gì, theo thứ tự nào, thế nào là xong, tốn bao nhiêu | [plan.md](plan.md) |
| Đã chốt gì, vì sao, còn gì để ngỏ | [decisions.md](decisions.md) |
| Port từ đâu cho từng task | [research/port-refs.md](research/port-refs.md) |
| Các hệ thống khác làm thế nào | [reina-zeron](research/reina-zeron.md) · [t3code](research/t3code.md) · [zoes](research/zoes.md) |
| Zeron hiện có gì | [dữ liệu usage theo harness](research/zeron-data-sources.md) · [plugin làm được gì](research/zeron-plugins.md) |

## Tóm tắt thiết kế

- **Log gốc là nguồn sự thật.** Reader cho từng provider đọc tăng dần (offset cộng hash bảo vệ) vào ledger SQLite `<store_root>/usage.sqlite3`. Sự kiện trực tiếp chỉ dùng cho những gì đang diễn ra (context, hạn mức) và để báo "quét lại ngay".
- **Khử trùng lặp nằm trong DB.** Khoá chính lấy từ nội dung bản ghi, gộp theo Max/Min/Exact. Quét lại hay import lặp lại không làm đổi số.
- **Lưu token, tính tiền lúc truy vấn**, bằng micro-USD. Đổi bảng giá hay đặt giá riêng thì số cũ cập nhật theo. Mỗi con số ghi rõ nguồn: provider báo, tính theo giá model, hay không định giá được.
- **Mỗi máy một ledger, gộp lúc đọc** theo dấu vân tay nguồn, nên không đếm hai lần.
- **Trang Usage là built-in, không phải plugin**, vì mobile không chạy plugin. Plugin được đọc ở P4.
- **Hạn mức:** giữ probe HTTP hiện có, thêm cập nhật trực tiếp từ stream, window có `id/kind/window_minutes`, pace, và các luật merge học từ zoes (bỏ window đã reset, tranh chấp probe/stream, gắn với login).

## Tiến độ

| Phần | Trạng thái |
|---|---|
| Khảo sát reina-zeron, t3code, zoes, plugin và dữ liệu của Zeron | Xong |
| Spec và plan | Xong |
| P0 nền tảng | Chưa bắt đầu |
| P1 lịch sử token/cost | Chưa bắt đầu |
| P2 hạn mức | Chưa bắt đầu. Có thể chạy song song với P1 |
| P3 chia theo chat/project, import/export, nhiều máy | Để bản thứ hai |
| P4 plugin, P5 mobile | Để sau |

**Bước tiếp theo:** chốt các mặc định trong [decisions.md](decisions.md#câu-hỏi-còn-mở). Sau đó làm P0: T0.1, T0.2, T0.3, mỗi task một luồng Devin. Tiếp theo chia P1 và P2 chạy song song (xem [plan.md](plan.md#cách-làm)).
