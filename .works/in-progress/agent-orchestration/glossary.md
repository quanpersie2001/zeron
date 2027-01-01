# Glossary dùng chung

[Trang chính](README.md) · [Thuật ngữ Task](task-workledger/README.md)

| Tên chuẩn | Nghĩa khi đọc UI hoặc gọi tool | Tên kỹ thuật cần nhận ra |
|---|---|---|
| Chat | Hội thoại có lịch sử và ID riêng | Chat, một số bề mặt cũ dùng thread hoặc session |
| Top-level chat | Chat độc lập | Không có parentChatId |
| Child chat | Chat do agent giao việc, báo về parent | childKind = subagent, trước đây Child thread |
| Side chat | Người dùng hỏi bên lề cạnh chat đang làm | childKind = side theo thiết kế PR1 |
| Branched chat | Chat độc lập tách từ một mốc lịch sử | ForkKind::Branch theo thiết kế PR1 |
| Parent chat | Quan hệ cha đang được dùng để điều phối hoặc hiển thị | parentChatId |
| Source chat | Nguồn chép lịch sử, có thể khác parent | sourceChatId |
| Subagent | Trợ lý nội bộ của harness, không có địa chỉ chat Zeron riêng | subagentRef |
| Agent | Tác nhân hoạt động trong chat | Phân biệt với harness, provider và model |
| Harness | Chương trình chạy agent như Claude Code, Codex, Pi hoặc OpenCode | HarnessId |
| Provider | Bên cung cấp model như Anthropic, OpenAI hoặc OpenRouter | Trong code và CLI cũ, “provider” đôi khi chỉ harness |
| Harness session | Phiên của harness mà chat đang nối tới | harness_session_id |
| Turn | Một lượt xử lý của agent | Có thể bị ngắt hoặc chờ |
| Assignment | Một lần giao việc theo dõi riêng | DelegatedTask, taskId cũ |
| Result | Câu trả lời cuối hoặc dấu hiệu thiếu câu trả lời của lần giao đó | DelegatedTask.result và trạng thái |
| Wake | Tín hiệu đưa kết quả hoặc câu hỏi về parent để tiếp tục | Có thể gộp nhiều kết quả |
| Waiting | Có thể tiếp tục tự động | Session.waiting |
| Needs you | Cần người dùng xử lý | AwaitingInput cần phân loại theo nguyên nhân |
| Question | Hỏi thông tin | UserInputQuestion |
| Approval | Xin quyền thực hiện hành động | is_approval |
| Sign-off | Người dùng xác nhận kết quả nghiệp vụ nếu cần | Tùy chọn tương lai |
| Background command | Lệnh shell chạy nền | BackgroundTask |
| Project | Nhóm logic trên giao diện. Có thể gồm nhiều thư mục và thiết bị | project_key |
| Space | Thư mục đã đăng ký trên một thiết bị, dùng để kiểm tra phạm vi thao tác. Tham số project của tool cần resolve tới đích cụ thể | Space |
| Environment | Checkout hoặc thư mục thực tế trên một thiết bị, có thể dùng chung giữa các chat | [View đề xuất](environment/placement.md) |
| Remote Control | Điều khiển chat từ thiết bị khác, giữ nguyên máy chạy | Định tuyến lệnh |
| Placement | Chọn thiết bị và nơi chạy công việc | [Chọn đích](environment/placement.md) |
| Workspace Transfer | Chuyển nội dung workspace theo phạm vi đã chọn | [Thực thi nhiều máy](execution.md) |
| Teleport | Bàn giao quyền chạy của chat hiện tại sang thiết bị khác | [Thiết kế](teleport.md) |
| Take over | Đổi parent của child chat, giữ nguyên nơi chạy. Người dùng yêu cầu, agent ở chat mới thực hiện | [Thiết kế](delegation/takeover.md) |
| Native resume | Tiếp tục phiên tương thích bằng cơ chế của harness | Cần xác minh theo adapter |
| Context handoff | Dùng ngữ cảnh bàn giao để tiếp tục bằng phiên mới | Giữ lịch sử chat logic |
| Device | Máy chạy chat | deviceId |
| Checkout | Bản làm việc của repo. cwd có thể là thư mục con | checkout_identity |
| Worktree | Checkout Git riêng | WorktreeSpec |
| Git branch | Nhánh mã nguồn | Chat.branch |
| Task | Mục tiêu cần giữ qua nhiều lượt hoặc chat | workId đề xuất |
| WorkLedger | Lịch sử thay đổi trong Task | Không cần ID người dùng quản lý riêng |

## Áp dụng

Đổi “Child thread” thành “Child chat” ở UI, mô tả tool và hướng dẫn agent cùng đợt. Dùng “Harness session” khi nói về phiên của harness. Giữ nguyên tên CLI bên thứ ba, dữ liệu lịch sử, RPC, khóa locale, ID plugin và thông báo lỗi nguyên văn. Không thay hàng loạt từ thread trong code xử lý luồng hệ điều hành. Kiểm tra bản dịch theo nghĩa và ngữ cảnh hiển thị. Mobile cùng từ vựng, có thể phát hành sau desktop.
