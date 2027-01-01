# Dữ liệu vào và ra đề xuất

Đây là ví dụ hợp đồng cho discussion, chưa phải JSON Schema phát hành. Tên trường mới trong ví dụ dùng snake_case. Adapter ánh xạ trường legacy. Cần chốt quy ước casing trước khi freeze API.

## Giao hai việc độc lập

```json
{
  "requests": [
    {"request_id":"p7-a","project":"api","prompt":"Review retry sau restart.","work_id":"W7","wake":"all"},
    {"request_id":"p7-b","project":"web","prompt":"Review hiển thị retry.","work_id":"W7","wake":"all"}
  ]
}
```

```json
{
  "results": [
    {"index":0,"ok":true,"chat_id":"A","assignment_id":"A1","stage":"sent"},
    {"index":1,"ok":false,"chat_id":"B","stage":"created","error":"SEND_FAILED","retryable":true}
  ]
}
```

**Quy tắc.** Mảng có từ 1 đến 32 phần tử. delegate_work đòi prompt khác rỗng. start_chats có thể mở chat rỗng nhưng phải trả trạng thái idle. Nếu cấu hình provider hoặc model không hợp lệ, báo rõ trường lỗi. Không bỏ qua tùy chọn không được hỗ trợ. Kiểm tra quyền và đích trước khi tạo. Khi isolation là worktree, kiểm tra các ràng buộc cùng thiết bị, cloud, cwd và branch của phiên bản engine hiện hành.

**Retry.** Với request_id, ràng buộc khóa vào caller, loại thao tác và đích. Với auto, đích yêu cầu là chính sách chọn máy và các điều kiện đầu vào. Máy thực tế đã chọn được lưu riêng. Khi retry, tra lại lần giao cũ trước khi cân nhắc chọn lại theo [quy tắc nhiều máy](../execution.md). Lưu kết quả từng bước. Cùng khóa và payload trả kết quả trước hoặc tiếp tục đúng bước dở sau khi đối chiếu. Cùng khóa khác payload báo xung đột. Không có khóa thì không tự gộp hai prompt giống nhau. Cần chốt thời hạn giữ và cách trả lỗi khi hết hạn.

## Nhắn và dừng

```json
{"requests":[{"chat":"A","text":"Thử thêm trường hợp offline.","mode":"queue","request_id":"p7-c"}]}
```

```json
{"chat":"A","assignment_id":"A1"}
```

send_messages cần text không trống và mỗi đích một lần trong batch. Phản hồi nêu mode đã áp dụng, message_id, queue_id hoặc assignment_id nếu có. Với stop_chat, kiểm tra A1 thuộc A. Nếu A1 đã xong mà A2 đang chạy, trả A1 đã kết thúc. Không dừng A2.
