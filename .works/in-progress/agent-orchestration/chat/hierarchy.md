# Quan hệ giữa các chat

[Glossary](../glossary.md) · [Side chat và Branch đã làm ở PR1](../../../done/side-chat-branch.md) · [Phiên provider](provider-session.md)

| Ý định | Ai mở | Lịch sử ban đầu | Kết quả tự về |
|---|---|---|---|
| Mở top-level mới | Người dùng hoặc agent khi được yêu cầu | Prompt mới hoặc trống | Không |
| Giao việc cho child | Agent trong top-level | Prompt giao việc và dữ liệu được cấp | Có |
| Hỏi bên cạnh bằng Side chat | Người dùng | Ngữ cảnh tại mốc được chọn theo khả năng adapter | Không |
| Branch từ phản hồi cũ | Người dùng | Lịch sử đến mốc tách | Không |
| Dùng subagent nội bộ | Provider | Do provider quản lý | Nội bộ provider |

Quan hệ chứa và quan hệ nguồn phục vụ hai câu hỏi riêng. Branch giữ source để quay về bản gốc nhưng đứng độc lập. Side chat nằm cạnh parent và không tham gia nhóm chờ kết quả. Child cần parent để chuyển kết quả dù không sao chép lịch sử. Nếu người dùng tách từ một câu trả lời cũ, phải loại mọi tin sau mốc đó khỏi ngữ cảnh ban đầu.

Theo hướng PR1, giữ đường tạo Side chat khi chat chính đang chạy, kiểm tra thao tác từ menu và lệnh /side. Nếu adapter chỉ có thể dựng lại một phần lịch sử, nêu mức độ thiếu. Không hứa sao chép trạng thái nội bộ của provider. [Edit](../../message-edit/README.md) có phạm vi riêng. Không tự sửa lịch sử hoặc đổi nhánh Git khi người dùng chỉ muốn tách hội thoại.

Chỉ giao việc một tầng trong đợt này. Child và side không được mượn parentId khác để tạo thêm cấp. Khi cần một nhóm độc lập, người dùng có thể mở top-level khác. Việc cho phép helper nội bộ tuân theo khả năng và chính sách provider.
