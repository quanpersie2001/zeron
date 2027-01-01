# Tương thích và chuyển đổi

[Catalog](catalog.md) · [Proto hiện hành](../../../../crates/proto/src/delegation.rs)

| Lời gọi cũ | Hướng dẫn cho phiên mới | Điều phải bảo toàn |
|---|---|---|
| create_chat, create_chats | delegate_work hoặc start_chats | Phân giải kind theo ngữ cảnh cũ, kể cả khi bỏ trống, xét từng phần tử |
| send_message | send_messages | Chuyển thành batch một mục, giữ kết quả cũ cho caller cũ |
| get_chat | read_chat | Giữ metadata và pending request |
| task_status | list_chats | Giữ lọc theo assignment và quan hệ parent |
| interrupt_chat, cancel_task | stop_chat | Đích là lượt hay assignment phải được giữ chính xác |
| respond_to_input | answer_question | Không dùng alias để vượt giới hạn approval |
| list_harnesses, list_models | list_providers | Giữ device, provider, model và định dạng phản hồi cũ |

Đề xuất ẩn alias khỏi discovery mới, vẫn nhận lời gọi ít nhất hai bản phát hành **và** sáu tháng. Đây là thời hạn dự kiến, chưa phải cam kết phát hành. Không gỡ alias nếu phiên lưu lâu hoặc plugin còn phụ thuộc mà chưa có đường tương thích.

1. Phát hành reader, phân loại tên mới, quy tắc lọc prompt, formatter và mapping lịch sử trước khi phát sinh tên mới. Kiểm tra cả CLI và MCP.
2. Thử ma trận client cũ/mới × engine cũ/mới, phiên resume, máy offline và plugin. Không đổi childKind, ForkKind, ForkSideChat, DelegatedTask, khóa locale hay API plugin chỉ vì đổi chữ hiển thị.
3. Bật discovery theo capability. Chọn một bộ tên cho mỗi phiên. Khi engine cũ không bảo đảm ràng buộc mới, báo rõ thiếu khả năng. Không bỏ work_id âm thầm.
4. Sau rollback, phiên cũ vẫn đọc được lịch sử. Kiểm tra đồng bộ không lộ prompt của delegate_work, start_chats và send_messages. Không ghi đè transcript cũ bằng tên đã đổi.

Đừng đổi nghĩa mặc định của create_chat thành “chat độc lập” trong khi prompt cũ còn dùng để giao việc. Đây là lý do chọn start_chats dù từng cân nhắc dùng lại create_chat.
