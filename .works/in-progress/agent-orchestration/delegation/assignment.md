# Assignment · một lần giao việc

[Kiến trúc](../architecture.md) · [Queue](../messaging/queue.md)

Một Assignment cần trả lời được ai giao, ở lượt nào, cho chat nào, chạy ở đâu, và kết quả nào thuộc lần giao đó. Dùng assignmentId khác chatId. Ví dụ parent giao A1 cho B để review, sau đó giao A2 cho chính B để kiểm tra bản sửa. Khi dừng A2, A1 vẫn có kết quả riêng.

| Giai đoạn logic | Dữ kiện tối thiểu |
|---|---|
| Nhận yêu cầu | Danh tính parent, parent turn, request_id nếu có, đích và chỉ dẫn |
| Tạo hoặc chọn chat | childChatId, thiết bị, project, checkout, provider và model thực tế |
| Xếp hoặc gửi tin | messageId, queue entry nếu có, mốc trước lượt chạy |
| Đang làm | Trạng thái hiện hành, câu hỏi hoặc yêu cầu quyền |
| Kết thúc | completed, failed hoặc cancelled có căn cứ, thời điểm, result và nguồn |
| Chuyển kết quả | Trạng thái delivery và wake message ID |

**Tạo mới.** Kiểm tra prompt có nội dung trước khi tạo child. Nếu không chỉ định provider, đề xuất ưu tiên provider của parent và model tương thích, kiểm tra trên máy đích. Nếu không có thì báo phương án khả dụng thay vì ngầm đổi. Tôn trọng cấu hình riêng của Cloud và giới hạn quyền. Trả cấu hình thực dùng.

**Tiếp tục.** Một lời chỉnh trong lượt hiện tại giữ assignment nếu provider nhận được steer. Một yêu cầu công việc mới cho child đã rảnh có assignment mới. Tin chờ lượt kế tiếp có queue ID để theo dõi trước khi chạy. Cần chốt cấp assignmentId ngay khi xếp hay khi gửi. Cả hai cách đều phải truy được một tin sau restart.

**Theo lô.** Mỗi phần tử độc lập, tối đa 32 trong đề xuất. Không dùng hai phần tử cùng batch để biểu diễn phụ thuộc thứ tự. Trả theo thứ tự đầu vào, kèm index, lỗi và các ID đã cấp. Hai prompt giống hệt vẫn hợp lệ cho hai người kiểm tra độc lập. Chỉ chống trùng dựa trên request_id được cấp rõ.

**Kết quả tự do.** Đọc final reply thuộc đúng lượt. Nếu child đã sửa code rồi kết thúc không có chữ, báo thiếu reply kèm liên kết chat và diff nếu xác định được. Không gán thất bại hoặc thành công nghiệp vụ dựa vào độ dài reply.

## Gắn kết quả với đúng lượt

Tận dụng [DelegatedTask](../../../../crates/proto/src/delegation.rs) sau #1597. Đã có ID, parent, parent turn, child, message, baseline, trạng thái, kết quả và delivery. Phần cần khảo sát thêm là khóa retry có phạm vi, workId tùy chọn và tham chiếu tin trả lời chính xác. Tránh tạo bản ghi thực thi thứ hai cạnh supervisor.

| Dữ liệu | Dùng để làm gì | Vì sao chưa đủ để xác nhận kết quả |
|---|---|---|
| Chat và message ID | Tìm đích và mốc yêu cầu trong transcript | Tin steer có thể nhập vào lượt đang chạy |
| Session và last_completed_turn | Đọc tình trạng gần nhất của chat | Lượt mới có thể đã thay thế chỉ dấu của lượt cũ |
| RunHandle | Điều khiển tiến trình và mailbox | Provider có thể giữ runtime qua nhiều lượt |
| Command ID | Theo dõi một lần dispatch | Retry logic có thể phát sinh ID command mới |
| [Run journal](../../../../crates/engine/src/run_journal.rs) | Khôi phục tiến trình và mốc lượt | Không chứng minh parent đã nhận kết quả hoặc tác động bên ngoài có thể lặp |
| Delivery message ID | Đối chiếu lần đánh thức parent | ACK không xác nhận model đã xử lý xong |

Ví dụ A1 yêu cầu viết API, tin tiếp theo sửa tên trường trong lúc agent làm, A2 xếp sau để kiểm tra. Nếu adapter nhập chỉ dẫn vào lượt đầu thì kết quả đó thuộc A1. Đọc theo vị trí tin yêu cầu, mốc lượt và ID kết quả. Không lấy reply cuối toàn chat hoặc so đồng hồ hai máy. Lưu mốc đủ để phục hồi khi kết nối MCP ban đầu đã mất.

[deliver_prompt](../../../../crates/engine/src/doc_host.rs#L7596) và [steer_now](../../../../crates/engine/src/sessions.rs#L2712) là nơi cần kiểm tra cách adapter nhận chỉ dẫn. Có trường hợp phải hoãn hoặc ngắt công cụ đang chạy. Trả hành vi thật cho caller. Giới hạn 32 phần tử mỗi batch chưa giới hạn tổng số child đang chạy qua nhiều lần gọi.
