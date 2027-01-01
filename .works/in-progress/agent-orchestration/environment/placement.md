# Chọn nơi chạy chat

[Kiến trúc](../architecture.md) · [Tạo và phục hồi worktree](worktree.md)

Đối chiếu code tại `a4cea49a6`. Environment là tên dùng trong thiết kế cho một checkout hay thư mục cụ thể trên một thiết bị. Các mode bên dưới diễn đạt lựa chọn sản phẩm. Xem capability thực tế trước khi gọi API.

## Ba quan hệ độc lập

Ví dụ chat P trên Mac giao cho A sửa API ở một linked worktree. Chat B dùng chính checkout của A để review. Chat C chạy test trên Linux với một clone khác của cùng repo.

| Câu hỏi | Dữ liệu cần đọc | Hệ quả |
|---|---|---|
| Ai nhận kết quả của A? | parentChatId và Assignment | B không nhận wake chỉ vì cùng checkout |
| B thấy các thay đổi chưa commit của A không? | deviceId và checkout thực tại thời điểm đọc | Có nếu dùng chung file. C không tự nhận các thay đổi đó |
| B và C đang kiểm tra cùng việc không? | workId, mục được giao, revision và nguồn | Cùng Task chưa chứng minh cùng phiên bản |
| Hiển thị thiết bị hay project trước? | Tùy chọn nhóm sidebar | Có thể đổi thứ tự mà giữ nguyên quyền, cwd và parent |

Một project logic có thể chứa nhiều Space. [project_key](../../../../crates/proto/src/view.rs#L196) dùng repository_id nếu có, nếu thiếu thì dùng space.id. [repository_identity](../../../../crates/engine/src/repos.rs#L433) xét root commit, có đường dự phòng theo remote hoặc local và thêm prefix thư mục con. Nhóm project chỉ phục vụ tìm và trình bày. Hai máy có thể lệch commit, dependency và cấu hình.

## Resolve trên thiết bị đích

1. Chọn device và Space cụ thể, kiểm tra quyền caller trên đó. Thất bại vì máy offline là Unreachable. Không thử đường dẫn trùng tên trên máy khác.
2. Với Git, [checkout_identity](../../../../crates/engine/src/repos.rs#L393) lấy toplevel và git-dir. ID hiện tính từ device ID và đường dẫn git-dir đã chuẩn hóa khi được. Giữ riêng root và subpath để hai chat trong hai thư mục con vẫn nhận ra checkout chung mà không mất cwd ban đầu. Với folder thường dùng identity của thư mục trên máy đích.
3. Khóa tra cứu đề xuất là cặp deviceId và checkoutId. Có thể suy ra view của checkout sẵn có. Không cần bản ghi Environment mới chỉ để nhóm chat. Đổi thiết bị, chuyển git-dir hoặc xóa rồi tạo lại có thể thay đổi hoặc tái sử dụng khóa. Khóa không chứng minh quyền sở hữu.
4. Đối chiếu membership tại lúc chọn và trước khi thực thi. [workspace_checkout](../../../../crates/engine/src/repos.rs#L1202) so đường dẫn canonical bằng chính xác root được duyệt hoặc một worktree đã đăng ký. Không suy rằng mọi subpath hoặc mọi thư mục bên cạnh được phép. Hai Space cùng checkout có thể khác phạm vi. Với Space trỏ thư mục con cần chốt cách giữ prefix khi đổi worktree trước khi mở rộng quyền.
5. Trả nơi chạy thực tế, khả năng dùng chung, độ mới và lý do từ chối. Chọn Environment không thay provider, model hay access. Profile nếu sau này có chỉ là cấu hình tiện dụng. Khi đổi provider, kiểm lại model, reasoning, options và quyền. Không tự nâng quyền khi không có chế độ tương đương.

[WorkspaceFiles::resolve_target](../../../../crates/engine/src/workspace_files.rs#L285) nhận đúng một chatId hoặc spaceId. checkoutPath chỉ dùng với Space. Chat projectless có đường xử lý cwd riêng. Không áp giả định mọi chat đều có Space. Giữ nguyên hành vi scratch, home cũ và Cloud. Khi API mới chưa hỗ trợ một đích, trả lỗi rõ và giữ đường gọi cũ hoạt động.

## Ba lựa chọn

| Lựa chọn | Đầu vào | Đảm bảo cần kiểm tra |
|---|---|---|
| shared | Chat nguồn | Dùng đúng checkout đã resolve. Hiện rõ nguy cơ hai chat cùng ghi |
| reuse | Một checkout đang có trên máy đích | Kiểm lại nó còn tồn tại, đúng repo và phạm vi. Không tạo mới khi mất |
| new-worktree | Repo, Space, base ref tường minh | Chốt commit trước khi tạo. Không tự sao chép thay đổi chưa commit, file ignored hoặc secrets |

Giữ mặc định hiện hành khi caller không chỉ định. Đường MCP `isolation: worktree` đang có điều kiện riêng trong [create_chat](../../../../crates/mcp/src/tools.rs). Không suy ra khả năng tạo worktree từ xa chỉ vì có remote chat. Không mở rộng quyền của API cũ bằng cơ chế chọn mới.

Khi review trên shared, ghi commit và trạng thái dirty lúc đọc. Nếu có sửa đồng thời, dùng diff hoặc snapshot đã chọn và nêu phần bị bỏ qua. Khi cần tái lập độc lập, yêu cầu revision có thể truy xuất tại đích. Worktree giúp tách file làm việc nhưng vẫn có thể dùng chung metadata Git, tài nguyên máy và thông tin xác thực.

## Kiểm tra trước khi phát hành

- Đổi cách nhóm Project → Device sang Device → Project, sau đó nhóm theo parent. Chat ID, đích, phạm vi và đường trả kết quả giữ nguyên.
- Hai child có cùng repo nhưng khác linked worktree phải có checkout riêng. Hai chat dùng alias đường dẫn hợp lệ trong cùng checkout nhận diện được file chung, vẫn kiểm quyền từng Space.
- Đích remote có cùng chuỗi cwd nhưng khác device không được chọn nhầm. Kiểm tra cả symlink, Windows, thư mục thường, repo lồng nhau và Space ở thư mục con.
- Không tự chuyển về main khi worktree bị xóa hoặc không quan sát được. Không chạy lại setup khi người dùng chỉ chọn reuse.
