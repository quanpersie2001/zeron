# Phạm vi và quyết định thiết kế

[Trang chính](README.md) · [Phản biện](design-review.md)

## Phạm vi đã nêu trong trao đổi

- Chuẩn hóa thuật ngữ và hành vi xuyên UI, tool, CLI, tài liệu và bộ đo. Phân biệt child với helper của provider. Người dùng kiểm soát Side chat và Branch.
- Chỉ cần một tầng giao việc ở giai đoạn hiện tại. Cần tìm và điều phối chat trên nhiều project. Giữ khả năng giao và nhắn theo lô.
- Không ép role hoặc workflow. Lịch chạy, workflow và Ticket chưa ưu tiên. Thiết kế Task phải giải quyết mất thông tin sau compact và phối hợp nhiều người trên cùng danh sách.
- Bộ đo cần đủ nhiều tình huống, lấy cảm hứng từ T3 và bổ sung ca lỗi thật.

## Quyết định 01/01/2027 · Thực thi trên nhiều máy

Áp dụng cả hai hướng [Durable Orchestration và Distributed Agent Execution](execution.md). Mục tiêu là điều phối các máy người dùng đang có và thử lại đúng phần bị gián đoạn, tránh làm lại phần đã thành công. Phạm vi bao gồm phục hồi, giới hạn đồng thời, chọn thiết bị và chuyển workspace khi cần.

Chưa chốt loại kho lưu, dùng outbox riêng hay mở rộng ledger, ngưỡng tài nguyên, thuật toán chọn máy hoặc định dạng chuyển code. Chưa bật auto mặc định. Phạm vi Task và WorkLedger giữ nguyên.

## Quyết định 01/01/2027 · Teleport

Đưa [Teleport](teleport.md) vào phạm vi Distributed Agent Execution. Mục tiêu là chuyển một chat đang tồn tại sang máy khác và tiếp tục công việc, kể cả khi có code chưa commit. Giữ tối đa một máy được chạy lượt mới. Việc bàn giao không đòi hỏi tạo Task.

Còn mở cách giữ ID ở tầng lưu trữ, nơi xác nhận chuyển quyền, khả năng nối phiên của từng provider và xử lý child đang chạy. [Mốc TP0–TP3](roadmap.md#teleport) là thứ tự thử đề xuất.

## Hướng thiết kế đang dùng

[Task và WorkLedger](task-workledger/README.md) là chuẩn nội dung cho Task. Các phương án lưu trữ, ví dụ review và khảo sát sản phẩm khác không bổ sung trường bắt buộc.

| Phần | Quy ước | Lý do |
|---|---|---|
| Chat | delegate_work giao việc, start_chats mở độc lập, send_messages nhắn tiếp. Mỗi tool nhận 1–32 mục | Giữ rõ ý định và khả năng chạy song song |
| Assignment | Giữ ID cho từng lần giao và chỉ chống trùng theo request_id | Hai reviewer có thể nhận cùng prompt. Một child có thể nhận nhiều việc |
| Queue | Chỉ cho sửa khi xác minh được tác giả và version | Nhiều chat dùng chung thiết bị |
| Task | title, goal, item và note theo nhu cầu. Liên kết final reply tự do | Người dùng cần tiếp tục sau compact và chia sẻ tiến độ với ít thao tác |
| Kết quả | Tách trạng thái thực thi, chuyển tin và kết luận công việc | Child có thể đã thay đổi code dù thiếu câu trả lời cuối |
| Search | Tìm theo tên và metadata trước, nội dung sau | Cần kiểm soát quyền nguồn và phạm vi dữ liệu khi offline |

## Những câu hỏi còn mở

1. Khi provider của parent không có ở đích, trả lỗi hay đề xuất lựa chọn thay thế? Có ngoại lệ nào cho voice khi phân quyền approval?
2. Chính xác sự kiện nào xác nhận đã nhận wake? Cấp assignmentId lúc xếp tin hay lúc gửi? Lưu request_id bao lâu?
3. Tìm tiêu đề có tự gồm archive không? Ai được mở nội dung máy khác? Còn dữ liệu gì khi máy ngủ?
4. Provider nào có thể đưa lại Task trước hành động đầu tiên sau compact giữa lượt? Khi máy tạo Task ngủ, thiết bị khác cần đọc hay cần ghi ngay?
5. Phát hành glossary desktop bao rộng để giảm xung đột upstream? Bao lâu mới được gỡ alias? Chạy model eval bằng quota nào?
