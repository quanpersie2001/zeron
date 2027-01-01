# Hàng đợi tin nhắn

[Interactions](interactions.md) · [Quyền](../delegation/permissions.md)

Queue giữ tin chưa gửi vào lượt xử lý. Nó khác danh sách child đang chạy và danh sách kết quả chờ chuyển về. Đợt nhỏ ưu tiên đọc queue. Chỉ mở ghi khi xác minh được ai xếp tin và tin còn trong queue.

## Dữ liệu đề xuất

Mỗi entry có queueId, targetChatId, authorChatId hoặc nguồn người dùng, authorDeviceId, createdAt, vị trí, version, trạng thái, nội dung theo quyền, request_id nếu có và liên kết tới assignment hoặc message khi đã cấp. Cùng thiết bị có thể chạy nhiều chat nên deviceId không đủ xác định tác giả.

| Thao tác | Điều kiện | Khi có tranh chấp |
|---|---|---|
| list | Có quyền xem đích | Trả version và phạm vi nội dung được phép đọc |
| edit | Chính tác giả, còn queued, đúng version | Không ghi đè nội dung đã sửa |
| cancel | Chưa gửi | Nếu đã chuyển, trả messageId và báo cần xem lại lượt |
| move | Còn queued, đúng mốc hàng đợi | Không đổi thứ tự tin của người khác ngoài phạm vi cho phép |
| send_now | Đích có thể nhận ngay và quyền còn hiệu lực | Nếu đang chờ approval thì từ chối, không giả định đã trả lời |

Đề xuất đổi thứ tự bằng ID mốc thay vì chỉ số mảng. Nếu hai chat có tin xen kẽ, giới hạn thao tác trong nhóm tin được phép. Khi dequeue và cancel cạnh tranh, chỉ một thao tác thắng. Nếu không biết provider đã nhận hay chưa, báo trạng thái chưa rõ và đối chiếu trước khi thử lại. Tin do client cũ tạo thiếu authorChatId giữ ở chế độ chỉ đọc cho agent.

**Ca dễ mắc.** B đang hỏi “dùng fixture nào?”. A xếp tin “fixture 2” vào lượt sau. B chưa thể kết thúc lượt để đọc tin. read_chat cần hiển thị cả pending question và queue. A trả lời đúng request, rồi hủy bản trùng của mình nếu nó chưa đi. Không tự biến mọi tin chờ thành câu trả lời.
