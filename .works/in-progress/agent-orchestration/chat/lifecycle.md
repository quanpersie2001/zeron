# Trạng thái chat và lượt chạy

[Assignment](../delegation/assignment.md) · [Delivery](../delegation/delivery.md)

| Trạng thái hiển thị | Dữ kiện | Hành động phù hợp |
|---|---|---|
| Idle | Chưa có lượt chạy hoặc đã đọc xong | Gửi việc mới |
| Working | Có lượt đang xử lý | Bổ sung chỉ dẫn nếu adapter hỗ trợ, hoặc xếp lượt sau |
| Waiting | Đang đợi kết quả có thể tự về | Xem đối tượng đang chờ, không poll |
| Needs you | Có yêu cầu phải do người dùng xử lý | Mở đúng yêu cầu |
| Completed | Có kết quả mới chưa xem | Đọc kết quả và mốc lượt |
| Failed | Có lỗi được xác nhận | Xem lỗi và phần đã thực hiện |
| Stopped | Lượt bị ngắt | Kiểm tra tác động trước khi tiếp tục |

Đây là quy ước hiển thị đề xuất. Offline và stale là thông tin độ mới đi kèm. Archived là thuộc tính quản lý danh sách. Không suy ra completed vì mất kết nối, không suy ra Task done vì người dùng đã đọc kết quả.

**Thứ tự khi nhiều tín hiệu cùng tồn tại.** Hiện yêu cầu đang chặn trước, kèm thông tin ai có thể trả lời. Sau đó hiện trạng thái lượt hiện tại, việc đang chờ và chỉ báo kết quả cũ chưa xem. Một child vừa bắt đầu lượt mới vẫn có thể còn kết quả lượt cũ cần giao.

Khi dừng parent, xử lý các child còn ràng buộc theo chính sách supervisor và ngăn đăng ký thêm việc từ turn đã dừng. Khi archive, cho biết ảnh hưởng đến child. Side chat và top-level tách nhánh không tự trở thành assignment bị hủy. Ghi riêng ý định dừng, xác nhận dừng và thời điểm kết nối lại.
