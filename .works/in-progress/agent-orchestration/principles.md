# Nguyên tắc thiết kế

[Trang chính](README.md)

1. **Bắt đầu từ ý định.** “Mở chat riêng” tạo cuộc trò chuyện độc lập. “Giao việc, báo tôi khi xong” tạo child có đường trả kết quả. “Sửa ý vừa nói” nhắm vào lượt đang chạy. Kiểm tra từng ý bằng hành động thực tế.
2. **Một khái niệm có một tên hiển thị.** Dùng cùng glossary cho UI, agent instructions, CLI, MCP, thông báo và tài liệu. Adapter chịu trách nhiệm ánh xạ tên đã lưu.
3. **Không ép quy trình.** Giao một việc không cần tạo Task. Agent nghiên cứu trả văn bản tự do. Vai trò như reviewer mô tả công việc. Quyền dựa trên danh tính, quan hệ và phạm vi được cấp.
4. **Phân biệt thực thi và chuyển giao.** Tạo chat, gửi prompt, bắt đầu chạy, kết thúc lượt, chuyển kết quả và hoàn thành mục tiêu là các sự kiện có thể thất bại độc lập.
5. **Không mất dữ liệu để làm sạch trạng thái.** Offline, thiếu final reply hoặc vượt retry budget phải hiện đúng nguyên nhân. Tránh tự chạy lại việc đã tạo side effect.
6. **Giới hạn tại engine.** Tool description hướng dẫn lựa chọn. Schema kiểm tra hình dạng. Engine xác thực người gọi, quyền và phiên bản khi thực hiện.
7. **Giữ đường lui.** Phiên cũ được dùng tên cũ theo nghĩa cũ. Tắt tính năng mới vẫn đọc được lịch sử. Không đổi dữ liệu lưu chỉ vì đổi glossary.
8. **Chỉ thêm bước nếu đo được lợi ích.** Đo số lần gọi, sai đích, việc bị quên, kết quả bị mất và chi phí. Nếu hai phương án đạt như nhau, ưu tiên cách ít thao tác và ít trạng thái hơn.
