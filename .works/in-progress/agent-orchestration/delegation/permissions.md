# Quyền điều phối

[Interactions](../messaging/interactions.md) · [Queue](../messaging/queue.md)

Đây là chính sách đích đề xuất. Kiểm tra trong engine cả khi client cũ gọi alias hoặc gửi RPC trực tiếp. Ẩn tool chỉ giảm chọn nhầm.

| Hành động | Ai được làm và điều kiện |
|---|---|
| Tạo Side chat, Branch | Người dùng qua UI |
| Giao việc cho child | Top-level được phép, parent phải là chat thực gọi |
| Tạo top-level riêng | Khi người dùng yêu cầu và caller có quyền |
| Nhắn, dừng, archive child | Parent đúng quan hệ và người dùng. Kiểm tra lại đúng lượt trước thao tác |
| Tương tác chat khác | Luồng peer riêng, kiểm tra phạm vi và chủ đích. Biết ID hay đặt peer=true chưa đủ chứng minh quyền |
| Trả lời question | Caller được phép, question còn hiệu lực, dữ liệu trong phạm vi chia sẻ |
| Quyết định approval | Người dùng theo chính sách đích, kể cả khi agent có full access. Rà riêng luồng voice trước khi thay đổi |
| Sửa queue | Tác giả tin hoặc người dùng có quyền. Tin cũ thiếu tác giả không suy từ device |
| Đọc Task và tin nhắn nguồn | Kiểm tra từng tài nguyên nguồn kể cả khi chat đã thấy liên kết |

Lấy caller từ kết nối đã xác thực. Ràng buộc tool với chat nguồn, workspace và thiết bị. Không cho payload tự khai quyền cao hơn. Mức truy cập child và thao tác retry không vượt giới hạn đã cấp. Khi quyền bị thu hồi trong lúc chờ, xác thực lại trước thi hành.

Không chuyển prompt, token hoặc nội dung riêng tư vào lịch sử đồng bộ thông qua tên tool mới. Khi trả lỗi, chỉ cho biết các ID caller có quyền xem. Kiểm thử quyền qua CLI, MCP, alias cũ, lệnh xếp hàng và retry sau restart.
