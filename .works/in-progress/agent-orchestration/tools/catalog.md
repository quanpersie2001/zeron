# Catalog tool đích

[Descriptions](descriptions.md) · [Schemas](schemas.md) · [Tương thích](compatibility.md)

Tên trong bảng là đề xuất cho discovery sau chuyển đổi. Một số tool hiện có ít trường hơn. Mỗi tool cần kiểm tra dữ liệu của từng caller. Danh sách hỗ trợ không mặc nhiên cấp quyền.

| Tool | Khi gọi | Dữ liệu hoặc tác động cần thấy |
|---|---|---|
| delegate_work | 1–32 việc độc lập | Từng child, assignment, cấu hình đích, lỗi từng mục |
| start_chats | Người dùng muốn chat độc lập | 1–32 top-level, không wake parent |
| send_messages | Tiếp tục chat có sẵn | 1–32 đích, mode thực tế và ID theo dõi |
| list_chats | Tìm theo tên, trạng thái, parent, project, device, archive | Phân trang, trạng thái và assignment theo quyền |
| read_chat | Đọc trạng thái hoặc lịch sử | Pending, queue, các mốc, cửa sổ tin nhắn |
| manage_queue | Kiểm tra và quản lý tin chờ | Entry ID, version, quyền và kết quả từng thao tác |
| answer_question | Trả lời thông tin | Request đã được xử lý, không trả lời approval |
| stop_chat | Dừng lượt cụ thể hoặc assignment đã định danh | Đã yêu cầu hay đã xác nhận, phạm vi ảnh hưởng |
| archive_chat | Đưa chat ra khỏi danh sách làm việc hoặc khôi phục | Trạng thái archive và tác động xuống child |
| wait_for_turn | Người dùng yêu cầu đợi lượt | Trạng thái đích hoặc timeout |
| wait_on_background | Đợi lệnh nền | Kết quả gắn với ID lệnh |
| whoami | Xác định caller | Chat và thiết bị nguồn |
| list_devices | Tìm máy | ID, online, khả năng |
| list_projects | Tìm project | ID, thiết bị, đường dẫn theo quyền |
| list_providers | Xem provider, model trên đích | Khả dụng, model, tuỳ chọn tương thích |
| create_task, list_tasks, read_task, update_task | Cần ghi nhớ hoặc phối hợp xuyên chat | [Task tối thiểu](../task-workledger/README.md) |

Giữ khả năng batch của create_chats và send_messages. Tên delegate_work thể hiện kết quả tự về, start_chats thể hiện chat độc lập. Không gộp hai thao tác bằng một cờ có nghĩa mặc định trái với trực giác.

**Phơi bày tool.** Top-level có nhóm giao việc. Child và side chỉ thấy nhóm tương tác phù hợp, không mở thêm cấp. Khi thiết bị thiếu capability, liệt kê đúng khả năng và trả lỗi thay vì giả lập thành công. Tính năng Task có thể tắt mà không ảnh hưởng giao việc thường.
