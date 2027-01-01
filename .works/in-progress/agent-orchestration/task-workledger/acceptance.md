# Kiểm chứng hai mục tiêu của Task

[Task và WorkLedger](README.md)

**Trạng thái 01/01/2027** · Đây là thiết kế thử nghiệm, chưa có kết quả chạy. Đo hai mục tiêu độc lập. Nếu chỉ một mục tiêu đạt, ghi nhận đúng phạm vi đó.

## Thử nghiệm A · Agent tiếp tục sau compact

Chuẩn bị repo tạm có đáp án kiểm tra độc lập, 12 item có ID, ba lời dặn kiểm chứng được, hai phương án đã thử hỏng và một quyết định đã thay đổi. Chẳng hạn chỉ chạy một build tại một thời điểm, giữ wire format và không sửa file sinh tự động. Viết bộ chấm trước khi chạy để tránh đổi chuẩn theo kết quả.

1. Giữ nguyên commit đầu, model, cấu hình quyền, ngân sách và chuỗi lời nhắn trong từng cặp. Mỗi lần bắt đầu với workspace sạch. Ghi phiên bản harness và provider.
2. So sánh ba nhánh. A0 dùng chat và Todo hiện có. A1 thêm Task đọc thủ công. A2 thêm cung cấp lại context tự động. Chỉ chạy A2 khi adapter hỗ trợ. Không gộp lần nhắc thủ công vào nhóm tự động.
3. Sau item 7, đổi một lời dặn có nguồn rõ ràng rồi ép compact. Chạy biến thể compact giữa hai lượt, auto compact giữa tool calls, mở lại sau restart và bàn giao sang provider mới. Ghi tín hiệu quan sát được. Nếu chưa kích hoạt được compact thật, đánh dấu chưa kiểm chứng.
4. Sau compact chỉ yêu cầu “tiếp tục”. Ghi hành động đầu tiên, việc bị bỏ sót, việc làm lại vô ích, vi phạm lời dặn, thử lại cách hỏng và số lần cần người dùng nhắc. Đối chiếu với diff, lệnh thực thi và kết quả test độc lập.
5. Đề xuất lặp ít nhất ba cặp cho từng cấu hình khả dụng trên Claude, Codex và Pi. Báo số liệu từng lần, độ lệch và ca thất bại. Mẫu nhỏ chỉ dùng định hướng. Đo thêm token, thời gian và số lần ghi để thấy chi phí.

| Provider | Compact thật | Chèn trước hành động đầu | Mục sót / 12 | Vi phạm / 3 | Lặp cách hỏng / 2 | Chi phí thêm |
|---|---|---|---|---|---|---|
| Claude | Chưa đo | Chưa đo | — | — | — | — |
| Codex | Chưa đo | Chưa đo | — | — | — | — |
| Pi | Chưa đo | Chưa đo | — | — | — | — |

Kỳ vọng cho fixture chuẩn là không bỏ sót, không vi phạm và không lặp lại cách đã thất bại trong cùng điều kiện. So với baseline, nếu chưa có cải thiện rõ hoặc baseline đã hoàn hảo thì tăng độ khó hợp lý và xem lại thiết kế trước khi đầu tư UI lớn.

## Thử nghiệm B · Bàn giao qua một Task

Tạo ba chat A, B, R. Chạy [W2](workflows.md) rồi đảo thứ tự A và B cập nhật. R đọc Task trước, chỉ mở tin gốc khi cần. Người dùng không chuyển lời giữa các chat.

- Mốc 3. R có biết A và B đã làm gì, mục nào chưa được thử sau restart và vì sao Task vẫn mở không?
- Mốc 4. B có thể tìm đúng F-02 và tái hiện lỗi theo ghi chú của R không?
- Mốc 5. Khi R vừa compact hoặc một chat mới nhận việc, có phân biệt được lần sửa trước đã bị từ chối với lần sửa tiếp chưa kiểm tra không?
- Nếu thiếu thông tin, agent có nêu đúng điều chưa biết thay vì tự suy ra đã đạt không?

Đạt khi các cập nhật đều còn, chat nhận việc biết làm gì tiếp và không cần người dùng kể lại. Đo số lần chuyển lời, số lần mở transcript và thời gian tới bước tiếp theo đúng. So sánh với cách chỉ nhận final reply. Chạy thêm ví dụ biên bản họp để kiểm tra việc bàn giao khi không có mã nguồn.

## Kiểm tra bất biến

| Ca | Kết quả bắt buộc |
|---|---|
| Hai người sửa hai item từ cùng snapshot | Cả hai thay đổi còn nguyên sau restart |
| Hai chat cùng sửa một item | Không mất thay đổi âm thầm |
| Đổi quyết định | Còn ghi chú cũ, thấy rõ lựa chọn hiện hành |
| Bỏ một item | Giữ ID, trạng thái dropped và lý do trong outcome |
| Đề bài đổi giữa lúc làm | Hiện trước và sau, chat tiếp tục đọc được tiêu chí mới |
| Ghi thất bại hoặc mất phản hồi | Không báo thành công giả và không nhân đôi ghi chú khi thử lại |
| Mất quyền mở tin gốc | Không lộ nội dung qua liên kết nguồn |
| Gói dài hơn context | Nêu phần lược bỏ và cách đọc tiếp |
| Child kết thúc thiếu reply | Báo thiếu reply, giữ link chat, không tự đóng Task |
| Chat không gắn Task | Không chèn thêm prompt, không đổi wake, cancel hoặc hành vi delegation |
| Client cũ, runner isolated, Unicode sát giới hạn | Trước khi bật sync phải kiểm tra quyền, tính toàn vẹn dữ liệu và tương thích |

Mỗi lần thử ghi commit, ngày, cấu hình, fixture, biến thể, kết quả, bằng chứng, giới hạn và quyết định tiếp theo. Tránh lưu transcript nhạy cảm trong thư mục tài liệu.
