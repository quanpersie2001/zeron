# Quyết định

[← README](README.md)

## Đã chốt

| # | Quyết định | Vì sao | Bỏ hướng nào |
|---|---|---|---|
| D1 | **Log gốc của agent là nguồn sự thật cho token/cost.** Đọc log chính là import | Lần đầu mở có ngay lịch sử, kể cả session ngoài Zeron. Số khớp công cụ đếm độc lập. Log đủ hơn sự kiện trực tiếp (cache 5m/1h, advisor, `costUSD`). Chỉ có một nguồn số liệu | Ghi usage từ sự kiện trực tiếp của Zeron như reina: hai nguồn số sẽ lệch nhau |
| D2 | **Ledger SQLite riêng `<store_root>/usage.sqlite3`**, không đưa qua doc sync | Truy vấn nhanh, khử trùng lặp bằng khoá chính, import idempotent. Ledger là dữ liệu của từng máy | Cache JSON (t3code), cache trong RAM (reina, zoes), lưu vào Loro doc |
| D3 | **Khoá lấy từ nội dung, gộp theo Max/Min/Exact/Offset** | Claude lặp dòng khi stream, Grok ghi một lần đủ, Codex có bộ đếm cộng dồn. Cùng một luật áp cho quét lại, fork và import | Set `seen` trong RAM theo từng request |
| D4 | **Lưu token, tính tiền lúc truy vấn, đơn vị micro-USD** | Đổi bảng giá hay đặt giá riêng thì số cũ đúng theo. Không bị trôi số do cộng float | Lưu cost sẵn, dùng f64 |
| D5 | **Bảng giá LiteLLM, kèm bảng có sẵn trong binary và giá tự đặt** | Có tier context, tier fast, giá cache 1h. Lần đầu chạy offline không ra $0 | models.dev (reina): ít trường hơn |
| D6 | **Mỗi máy một ledger, gộp lúc đọc theo dấu vân tay nguồn** | Tài khoản và log vốn là của từng máy. Tránh đếm hai lần khi hai máy đọc chung một thư mục | Đồng bộ ledger qua cloud |
| D7 | **Trang Usage là built-in.** Plugin chỉ được đọc (P4) | Mobile không chạy plugin. Plugin không nhận được token và DB của plugin bị xoá khi gỡ, nên không làm nơi lưu được | Plugin bundled làm UI chính |
| D8 | **zeron-live chỉ cho harness không có log gốc, theo danh sách cố định** | Không bao giờ đếm hai lần. Journal cũ không có timestamp nên không backfill | Đọc lại run journal |
| D9 | **Bảng `session_link` giữ mọi session id từng thấy của một chat** | Chat row chỉ giữ id mới nhất, mà resume/fork có thể đổi id | Chỉ join theo `harnessSessionId` |
| D10 | **Hạn mức: giữ probe HTTP, thêm cập nhật từ stream và các luật merge học từ zoes** | Bỏ window đã reset, tranh chấp probe/stream, gắn kết quả với login. Đây đều là lỗi zoes đã gặp và có test | Viết lại toàn bộ probe |
| D11 | **Probe Claude qua CLI là tuỳ chọn dự phòng (T2.7)** | Không tốn token, không phải tự refresh OAuth. Nhưng mỗi lần phải chạy một tiến trình, và binary cũ có thể tốn một turn | Thay hẳn HTTP như zoes |
| D12 | **Một bảng ngưỡng dùng chung cho mọi nơi hiển thị** | zoes ship 75/90 trên iOS nhưng 80/100 trên desktop | Mỗi nơi tự đặt ngưỡng |
| D13 | **Quyền đọc và thư mục là riêng từng máy; `SetUsageSettings` không gọi từ máy khác được** | Điện thoại không được cấp quyền đọc file trên Mac | Cho gọi từ máy khác như các settings khác |
| D14 | **Không tự chuyển tài khoản hoặc model khi hết hạn mức** (ngoài phạm vi) | Đó là một tính năng riêng. Sau này dùng chung ledger và bảng ngưỡng | Port `routing/quota.rs` của reina |
| D15 | **Spec tiếng Anh, tài liệu `.works` tiếng Việt** | Spec giao thẳng cho agent. Tài liệu `.works` để bạn đọc | |

## Câu hỏi còn mở

Mỗi câu có sẵn đề xuất mặc định. Chốt khi bắt đầu P0; nếu không có ý kiến khác thì làm theo đề xuất.

| # | Câu hỏi | Đề xuất mặc định |
|---|---|---|
| Q1 | Giữ lịch sử mặc định bao lâu? | **92 ngày**, có lựa chọn không giới hạn. 1 triệu bản ghi chỉ khoảng 50 MB |
| Q2 | Bật ledger mặc định hay để người dùng tự bật? | **Bật mặc định**, nhưng đọc log của provider nào cũng phải xin quyền riêng |
| Q3 | Có route `/usage` riêng hay chỉ trang settings? | **Có route riêng** (sidebar, `mod+U`), cộng trang Settings → Usage cho phần cấu hình |
| Q4 | Khi không đọc được log gốc (ví dụ máy cloud), có dùng zeron-live cho Claude/Codex/pi không? | **Chưa.** Giữ danh sách cố định. Cần thì thêm bước kiểm tra "có log gốc không" cho từng nguồn |
| Q5 | Có thẻ usage trên header chat (token, tiền của chat này) không? | **Có, ở P3**, sau T3.1 |
| Q6 | P5 mobile: app viết bằng gì, màn hình tổ chức ra sao? | Khảo sát bằng Pi deepseek-flash trước khi ước lượng |
