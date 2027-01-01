# Người dùng thấy gì

[← README](README.md) · Chi tiết kỹ thuật: [spec.md](spec.md)

## Mở trang Usage

- Mở từ sidebar (mục **Usage**), phím tắt `mod+U`, hoặc command palette. Route `/usage`.
- Ba tab: **Cost · Tokens · Limits** (phím `C` / `T` / `L`).
- Bốn khung thời gian: **24h · 7d · 30d · 90d**. Khung 24h chia theo giờ, các khung còn lại chia theo ngày, theo múi giờ của máy và đúng khi đổi giờ mùa hè.
- Lọc theo thiết bị (tất cả hoặc một máy) và theo provider. Từ P3 có thêm nhóm theo project hoặc chat.
- App nhớ tab và khung đã chọn lần trước.

## Lần đầu

- Với mỗi provider có log trên máy, app hỏi **một lần**: "Zeron sẽ đọc số token từ `~/.claude/projects`, không bao giờ đọc nội dung tin nhắn." Có hai lựa chọn là **Cho phép** và **Không**.
- Khi đã cho phép, toàn bộ lịch sử còn trên đĩa hiện ra ngay, kể cả session chạy `claude` hoặc `codex` ngoài Zeron.
- Trong lúc đang quét, app hiện số đang có (mờ đi) kèm dòng "Đang cập nhật Claude Code…". Không bao giờ hiện "không có usage" khi chưa quét xong.

## Tab Cost và Tokens

- **Con số chính:** `$123.45`, hoặc `45.6M tokens`, kèm số session.
  - Nếu có phần tính theo bảng giá (không do provider báo), số tiền được ghi là **API estimate**. Bấm vào để xem giải thích, ví dụ "đã loại 3% token của các model chưa có giá".
- **Từng provider:** tỉ trọng, số session, biểu tượng.
- **Biểu đồ cột chồng** theo giờ hoặc ngày, mỗi provider một màu, có tooltip.
- **Thanh tỉ trọng:**
  - loại token: input không cache, đọc cache, ghi cache, output;
  - loại chi phí;
  - standard và fast.
- **Bảng chi tiết** chuyển được giữa **theo model**, **theo thời gian**, **theo project** và **theo chat** (hai kiểu sau từ P3). Bấm một dòng chat sẽ mở chat đó.
- **Mục "Ngoài Zeron"** gom các session không thuộc chat Zeron nào (P3).
- **Thông báo về nguồn**, mỗi loại hiện một lần:
  - thư mục không đọc được;
  - "N bản ghi lỗi đã bỏ qua";
  - "Máy X không có trong số liệu (đang offline hoặc cần cập nhật)".

## Tab Limits

Mỗi provider một khối, mỗi tài khoản một cột, mỗi loại window một hàng (phiên 5 giờ, tuần, tuần theo model, tháng).

- **Thanh mức dùng** có vạch pace, kèm "đã dùng 62% · reset Thứ Năm 14:00".
- **Pace:** *Nhanh hơn nhịp*, *Đúng nhịp* hoặc *Chậm hơn nhịp*. Khi đang nhanh hơn nhịp thì hiện thêm "hết sau 1 ngày 4 giờ".
- **Extra usage (credits):** hàng "còn / đã hết" nếu tài khoản có.

Trạng thái và câu chữ:

| Tình huống | Hiện |
|---|---|
| Số mới | "Kiểm tra 2 phút trước" |
| Probe lỗi, còn số cũ | Thanh mờ, "Đang hiện số gần nhất" |
| Chưa đọc được lần nào | "Chưa có số hạn mức" |
| Chạm 100% | Thẻ `Limited` + "mở lại 14:05", chỉ khi window chưa reset |
| Token hết hạn | "Số liệu sẽ có lại sau session tiếp theo" (không để trống) |
| Login hoặc CLI không hỗ trợ | "Login này không có số usage" / "Cập nhật <CLI> để xem usage" |
| Cần đăng nhập | Nút đăng nhập |

Đếm ngược làm tròn phút lên (`45m`, `2h 10m`, `3d 4h`). Giờ reset ghi "14:05" nếu là hôm nay, ngày khác thì "Thứ Sáu 14:05". Window đã qua giờ reset thì biến mất cho tới khi có số mới.

Hạn mức cập nhật ngay trong lúc agent đang chạy, không phải chờ probe 5 phút. App không probe khi không có cửa sổ nào đang mở.

## Settings → Usage

- Bật/tắt Usage, thời gian giữ lịch sử (mặc định 92 ngày, có lựa chọn không giới hạn).
- Quyền đọc theo từng provider (Cho phép / Không), có hiện đường dẫn. Chỉ đổi được ngay trên máy đó; máy khác không đổi hộ được.
- Bật/tắt tải bảng giá model, kèm trạng thái bảng giá (mới / cache / bảng có sẵn / không có).
- **Giá model:** đặt giá riêng theo USD cho mỗi triệu token, và "tính như model khác" (alias).
- **Import file…**, **Export…**, **Import folder…** (ví dụ bản sao `~/.claude` từ máy khác), cùng danh sách thư mục đã thêm (P3).
- Vùng nguy hiểm: "Xoá lịch sử usage", sau đó app quét lại từ đầu.

## Chỗ khác trong app

- **Thẻ provider** trong Settings → Providers có thêm dòng pace (P2).
- **Vòng trên rail** (tuỳ chọn): hiện window sát hạn mức nhất của tài khoản đang dùng. Bấm vào sẽ mở tab Limits.
- **Mobile:** ba tab giống desktop (P5).
- **Plugin:** đọc được bản tổng hợp và nhận sự kiện `usage.recorded` (P4). Plugin không bao giờ thấy credential hay đường dẫn log.

## Không có (lúc này)

- Tự chuyển tài khoản hoặc model khi hết hạn mức.
- Đối soát với hoá đơn của provider.
- Đồng bộ ledger qua cloud. Mỗi máy giữ ledger của mình, app gộp lúc xem.
- Đọc nội dung hội thoại.
