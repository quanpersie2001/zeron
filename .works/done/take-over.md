# Take over · Chuyển child chat sang parent khác

Đã gộp ngày 01/01/2027 trong [#26](https://github.com/quanpersie2001/zeron/pull/26) tại `ddb69a3f1`. [#27](https://github.com/quanpersie2001/zeron/pull/27) dọn bộ test. Xác nhận cả hai có trong `origin/master` tại `4d9625b04`.

Chat B gọi `take_over_children` với `from` trỏ tới A. Các child chat trực tiếp chưa archive của A chuyển sang B. Child đang chạy tiếp tục chạy trên máy hiện tại. Side chat và Branch ở lại. Tool trả trạng thái, kết quả gần nhất và câu hỏi đang mở. Approval vẫn thuộc người dùng.

- Nếu quyền của child rộng hơn B thì từ chối toàn bộ yêu cầu. Gọi lại khi A không có child mới trả danh sách rỗng.
- A và B phải ở cùng máy. Tin đang gửi dở vẫn có thể đến A. Nếu crash đúng lúc chuyển, người dùng yêu cầu Take over lại.
- [Test tại bản đã gộp](https://github.com/quanpersie2001/zeron/blob/4d9625b04/crates/engine/tests/delegation.rs#L1028) bao gồm chuyển kết quả, follow-up, thư mục kế thừa và quyền.

Xem [hành vi chi tiết](../in-progress/agent-orchestration/delegation/takeover.md). [Phục hồi khi giao việc](../in-progress/agent-orchestration/delegation/recovery.md) và [chuyển máy chạy](../in-progress/agent-orchestration/teleport.md) là các phần riêng.
