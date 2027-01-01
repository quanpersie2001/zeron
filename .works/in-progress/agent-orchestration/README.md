# Agent Orchestration · Zeron

Thiết kế ban đầu đối chiếu Zeron `a4cea49a6`. Đã cập nhật [trạng thái triển khai](roadmap.md) theo `origin/master` tại `4d9625b04` ngày 01/01/2027. [Glossary #25](../../done/glossary.md) và [Take over #26](../../done/take-over.md) đã merge. Tiếp theo là kiểm chứng recovery.

Một chat có thể tìm lại cuộc trao đổi ở project khác, giao hai phần việc độc lập, sửa chỉ dẫn trong lúc chạy và nhận đúng kết quả dù engine khởi động lại. Khi công việc dài qua nhiều phiên hoặc nhiều agent cần nhìn chung tiến độ, người dùng có thể gắn thêm Task.

## Bắt đầu từ tình huống thực tế

| Muốn hiểu | Đọc |
|---|---|
| Đang code dở trên laptop, chuyển chat sang máy khác thế nào? | [Teleport](teleport.md) · [Lộ trình](roadmap.md#teleport) |
| Máy đích đã nhận việc nhưng mất mạng, Retry làm gì? | [Thực thi bền vững trên nhiều máy](execution.md) |
| Bắt đầu thiết kế PR từ code và test nào? | [Bản đồ implementation](implementation.md) · [Question và Approval](delegation/approval-implementation.md) |
| Muốn phản biện thiết kế từ đầu, chưa đọc kết luận cũ? | [Đề bài độc lập và 6 hướng kiểm chứng](design-review.md) |
| Chat nào được tạo khi hỏi bên lề, tách nhánh hay giao việc? | [Glossary](glossary.md) · [Quan hệ chat](chat/hierarchy.md) · [Trạng thái](chat/lifecycle.md) |
| Chat nối lại phiên provider cũ thế nào, mất phiên thì sao? | [Phiên provider và ngữ cảnh](chat/provider-session.md) |
| Chat chạy ở đâu và dùng chung file nào? | [Project và checkout](environment/placement.md) · [Worktree và retry](environment/worktree.md) · [20 ca kiểm chứng](environment/verification.md) |
| Parent giao việc và nhận lại kết quả thế nào? | [Kiến trúc](architecture.md) · [Assignment](delegation/assignment.md) · [Delivery](delegation/delivery.md) |
| Nếu máy ngủ, retry, crash hoặc gặp yêu cầu cấp quyền? | [Phục hồi](delegation/recovery.md) · [Quyền](delegation/permissions.md) |
| Parent hết quota, chuyển child chat sang chat khác thế nào? | [Take over](delegation/takeover.md) |
| Làm sao tìm chat trên nhiều máy và điều chỉnh việc đã giao? | [Search](chat/search.md) · [Queue](messaging/queue.md) · [Interactions](messaging/interactions.md) |
| Agent nhìn thấy tool nào và dùng tham số gì? | [Catalog](tools/catalog.md) · [Mô tả](tools/descriptions.md) · [Schema](tools/schemas.md) · [Tương thích](tools/compatibility.md) |
| Sau compact hoặc bàn giao, agent biết làm gì tiếp bằng cách nào? | [Task và WorkLedger](task-workledger/README.md) |
| Đo chất lượng thay đổi ra sao? | [Bộ chạy](evaluations/architecture.md) · [40 tình huống](evaluations/test-cases.md) · [Cách đo](evaluations/metrics.md) |
| Vì sao chọn hướng này? | [Nguyên tắc](principles.md) · [Đối chiếu 5 hệ thống](research/comparison.md) · [Quyết định](decisions.md) · [Lộ trình](roadmap.md) |

## Cách dùng

Bắt đầu từ [các quyết định và câu hỏi còn mở](decisions.md). Dùng [bản đồ implementation](implementation.md) khi chuẩn bị PR. Tài liệu tổng hợp từ chat “Lập Kế Hoạch Tích Hợp PR1”, [hồ sơ PR1](../../done/side-chat-branch.md) và trao đổi về Task, WorkLedger và Zoes. Các đề xuất chưa được kiểm chứng có bài thử riêng trong [phản biện thiết kế](design-review.md).
