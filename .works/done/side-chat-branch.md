# Side chat và Branch

> **Đã xong**, gộp ngày 31/12/2026 ở [#22](https://github.com/quanpersie2001/zeron/pull/22). File này ghi luật đang có hiệu lực. Hợp đồng RPC đầy đủ nằm trong `docs/mcp.md`, mục "Side chats, branches and child threads".

Việc nối tiếp: [phiên provider](../in-progress/agent-orchestration/chat/provider-session.md) và [sửa tin nhắn](../in-progress/message-edit/README.md). Child chat thuộc [Agent Orchestration](../in-progress/agent-orchestration/chat/hierarchy.md).

## Side chat

- Mở bằng nút **Side chat**, `/side`, `/side <câu hỏi>`, hoặc **Ask in side chat** khi bôi đen văn bản trong Workspace Rail.
- Chỉ tạo chat khi gửi tin đầu tiên. Đóng trước đó thì không để lại gì.
- Ngữ cảnh lấy lúc gửi tin đầu: đến lượt thành công gần nhất của chat nguồn. Nguồn đang chạy thì kèm câu hỏi đang xử lý, ghi rõ là việc làm dở.
- Không ngắt chat chính, không vào hàng đợi của chat chính, xong việc không đánh thức chat chính.
- Dùng cùng máy, thư mục, nhánh Git, agent và model với nguồn.
- Không lồng cấp: `/side` trong side chat tạo một side chat nằm cạnh. Không dùng được trong child chat.
- Mở trên máy hoặc dự án khác thì bắt đầu trống và nói rõ lý do.
- **Add to chat** chèn câu trả lời vào ô nhập của chat chính, không tự gửi.
- Lưu trữ chat gốc thì side chat ẩn theo; xóa chat gốc thì xóa theo.

## Branch

- Mở bằng **⋯ → Branch in new chat** ở câu trả lời kết thúc một lượt thành công.
- Tạo và mở ngay một chat cấp cao nhất, không có cha, không tự chạy. Có hội thoại đến hết câu trả lời được chọn.
- Độc lập với nguồn: lưu trữ, xóa bên này không ảnh hưởng bên kia.
- Dùng chung thư mục với nguồn, nên file không được cách ly.
- Rẽ được từ chat thường, side chat, child chat, và khi nguồn đang chạy. Chat trên Cloud chưa hỗ trợ.

## Mỗi câu hỏi có một nơi trả lời

| Câu hỏi | Nơi trả lời |
|---|---|
| Chat sống theo ai? | `parentChatId`. Branch để trống |
| Chat giữ vai trò gì? | `childKind`: `side` hoặc `subagent`. Dòng cũ có cha mà thiếu trường này đọc là side chat |
| Lịch sử chép từ đâu, đến đâu? | Phần `Fork` cuối cùng trong hội thoại: `forkKind`, `throughEntryId`, `runningRequest` |
| Lượt bắt đầu và kết thúc ở đâu? | `turns()` trong `zeron-doc`, đọc dấu `TurnMark` ghi lúc lượt kết thúc |

Mọi tính năng cần ranh giới lượt đều hỏi `turns()`, không tự suy ra từ trạng thái `Complete`: lượt lỗi và câu trả lời bị chen cũng mang trạng thái đó.

## Quyết định cần giữ

| Chọn | Vì sao |
|---|---|
| Một nút Side chat, luôn mang ngữ cảnh | Muốn bắt đầu sạch thì đã có chat mới |
| Branch không có cha | Nơi chat nằm là thứ phân biệt nó với side chat |
| RPC riêng `CreateFromHistory` | Máy chủ cũ bỏ qua tham số lạ trong `ForkSideChat` và sẽ tạo nhầm side chat |
| Giữ `ForkSideChat` làm lớp bọc mỏng | Client cũ còn gọi |
| Dòng chat mới dựng từ danh sách trường được phép | Chép cả dòng nguồn sẽ mang theo vai trò và phiên của nguồn |
| Agent không gọi được `CreateFromHistory`, `ForkSideChat` | Side chat và Branch là thao tác của người dùng |

## Chưa kiểm tra

- Hai máy thật, máy Cloud thật, và provider thật.
- Mobile: để sau.
