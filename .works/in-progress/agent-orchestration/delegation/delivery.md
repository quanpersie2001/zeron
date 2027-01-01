# Delivery · đưa kết quả về parent

[Phục hồi](recovery.md) · [Supervisor](../../../../crates/engine/src/delegation.rs)

Kết thúc lượt child và parent nhận kết quả có thể cách nhau lâu. Theo dõi riêng hai trục. Các tên dưới đây diễn giải trạng thái lưu hiện tại và điều kiện mong muốn.

| Delivery | Ý nghĩa | Bước tiếp |
|---|---|---|
| Pending | Có trách nhiệm chuyển kết quả | Đợi parent sẵn sàng hoặc đến lịch thử lại |
| Delivered | Đã có ID lần giao, còn cần kiểm tra xác nhận | Đối chiếu ID với bằng chứng phía nhận |
| Acknowledged | Có xác nhận hợp lệ cho lần giao | Không gửi lại vì parent chưa trả lời |
| Disposed | Đã kết thúc trách nhiệm theo hành động rõ ràng | Giữ nguyên lý do dừng hoặc bỏ |

Acknowledged chỉ phản ánh kênh chuyển giao. Không chứng minh model đã đọc hiểu, người dùng đã xem hay Task đã xong. Cần chốt tín hiệu xác nhận bền vững phía nhận trước khi triển khai.

## Khi nào đánh thức

- Với each, các kết quả đủ điều kiện có thể về sớm và được gom trong khoảng ngắn để giảm số lượt.
- Với all, giữ kết quả đến khi nhóm của cùng parent turn đã kết thúc. Không chờ mọi child từng tồn tại của parent. Kiểm thử trường hợp trộn hai chế độ trong cùng lượt.
- Question phải đến được bên biết câu trả lời khi nhóm chưa xong. Approval chuyển người dùng. Không để all tạo vòng chờ.
- Khi parent còn đang làm việc độc lập, giữ kết quả đến điểm có thể chuyển. Hướng dẫn agent kết thúc lượt khi hết việc độc lập. Tránh vòng lặp gọi status hoặc chờ tuần tự từng child.

## Ca phải bảo toàn

A1 đã xong, B1 còn chạy. Parent nhắn tiếp A2. Giữ A1 theo ID cũ ngay cả khi B1 chưa xong. Nếu parent restart sau khi ghi wake nhưng trước khi nhận ACK, đối chiếu messageId trước khi gửi lại. Nếu nhận trùng, phía nhận phải nhận ra cùng một lần giao. Không hứa exactly-once giữa hai tiến trình nếu chưa chứng minh được cả hai phía.

Nếu gắn Task, ledger tham chiếu kết quả từng assignment. Thử lại chuyển kết quả không tạo thêm hai bản ghi Task. Khi actual turn của provider bị lỗi sau khi nhận wake, hiển thị riêng “đã nhận tin” và “lượt xử lý lỗi”.
