# Tìm và đọc chat xuyên project

[Catalog](../tools/catalog.md) · [Case tìm kiếm](../evaluations/test-cases.md)

**Đợt đầu.** Mở rộng list_chats bằng query trên tiêu đề, status, cursor, giữ parent, project, device và bộ lọc archive. Dùng parent để trả lời “các child của tôi còn việc nào đang chạy?”. Không áp project hiện tại một cách ngầm định khi người dùng hỏi trên nhiều project.

1. Tìm trong tập chat người gọi được phép biết. Áp các bộ lọc đồng thời. Với thiết bị chưa đồng bộ, trả phạm vi đã tìm và phần thiếu.
2. Ưu tiên ID chính xác, tên chính xác, rồi tên khớp một phần. Chuẩn hóa Unicode và chữ hoa thường cho tên, giữ nguyên ID. Sắp xếp ổn định theo hạng, hoạt động gần nhất và ID.
3. Trả chatId, title, parent, project, device, provider, status, thời gian hoạt động, trạng thái archive, độ mới và link mở chat. Khi có quyền, kèm assignment còn mở. Dùng cursor gắn với bộ lọc. Đổi bộ lọc phải tìm lại.
4. Nếu có hai “Auth” trên Mac và VPS, đọc metadata và đối chiếu mục đích. Chưa phân biệt được thì yêu cầu chọn trước khi gửi hoặc dừng. Không thao tác trên kết quả đầu chỉ vì gần nhất.
5. read_chat lấy trạng thái và cửa sổ tin nhắn. Giữ cách phân trang lịch sử cũ. Trả pending request, queue theo quyền và mốc mới nhất để phát hiện dữ liệu đổi.

**Archive.** Mặc định cũ ẩn chat đã lưu trữ. Đề xuất tìm có tùy chọn bao gồm archive rõ ràng. Khi hỏi về việc cũ mà lượt đầu không có, thử lại có archive trước khi kết luận. Không tự mở lại chat chỉ vì đọc.

**Đợt sau.** Tìm trong nội dung tin nhắn theo từng máy, trả đoạn khớp, chatId và messageId. Thử truy vấn “rate limit” khi tiêu đề không chứa từ khóa. Tôn trọng quyền nguồn, không lập chỉ mục reasoning riêng tư. Phân biệt không có kết quả với máy offline, chưa lập chỉ mục hoặc không có quyền. Cần chốt giới hạn lưu, xóa và đồng bộ index trước triển khai.
