# Mô tả tool và hướng dẫn agent

Các câu tiếng Anh dưới đây là bản nháp để thử qua discovery thật. Đặt ý định quan trọng ở dòng đầu vì CLI có thể cắt ngắn. Schema và hướng dẫn chung phải cùng nghĩa.

| Tool | Proposed first line |
|---|---|
| delegate_work | Give 1–32 independent jobs to new child chats. Their results return automatically. Use send_messages for existing chats. |
| start_chats | Open separate top-level chats when the person asks for them. These chats do not report back to you. |
| send_messages | Send follow-ups to existing chats. Choose steer for a correction now or queue for a later turn. |
| list_chats | Find chats across projects and devices. Filter by parent to track your children. Include archived chats when needed. |
| read_chat | Read a chat's status, pending question, queue and recent messages. Use its ID when titles collide. |
| manage_queue | Inspect queued messages. Change only your own unsent entries using their current version. |
| answer_question | Answer an open information request by ID. Leave permission requests to the person. |
| stop_chat | Stop the intended turn. Provide the assignment ID when a child has multiple assignments. |
| archive_chat | Archive or restore a chat. Check what will happen to its children before archiving a parent. |
| wait_for_turn | Wait for a specific turn when asked. A timeout does not mean the work failed. |
| wait_on_background | Resume when a background shell command finishes. Use its command ID. |
| list_providers | Check which providers and models are available on a target device before choosing one. |

### Parent instructions

> Give each child the goal, relevant context, constraints and what to return. Continue independent work. When you have nothing left to do, end your turn. Zeron brings results back automatically. Check each batch item before retrying. Use the existing child for corrections.

### Child instructions

> Work on the assigned request. Report what changed, what you checked and what remains uncertain in your final reply. Zeron returns it to the parent. Ask for missing information through the available interaction channel.

Đo cả mô tả ngắn và đầy đủ. Kiểm tra parent không nhận hướng dẫn chỉ áp dụng cho CLI ngoài chat. Kiểm tra child không được chỉ dẫn nhắn ngược parent thêm lần nữa. Tránh đưa mọi chi tiết recovery vào prompt hệ thống nếu tool đã xử lý được.
