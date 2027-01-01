# Q27–Q28 · Phân biệt câu hỏi và yêu cầu cấp quyền

[Bản đồ implementation](../implementation.md) · [Ma trận quyền](permissions.md)

## Luồng hiện tại ở a4cea49a6

1. [MCP respond_to_input](../../../../crates/mcp/src/tools.rs#L2417) tìm chat, kiểm tra quan hệ, dùng request_id được truyền hoặc đọc pending hiện hành. Hàm tạo answers rồi xếp command.
2. [agent_gate](../../../../crates/engine/src/rpc/agent_gate.rs#L408) xem label trả lời có chứa lựa chọn yes và xét full access của caller. Điều này dùng nội dung câu trả lời để suy quyền. [Plugin agent](../../../../crates/engine/src/plugin_agents.rs#L144) cũng tạo RespondInput qua doc host. Cần kiểm tra riêng nguồn lệnh trên từng đường.
3. [Doc host](../../../../crates/engine/src/doc_host.rs#L7466) thử chuyển vào phiên đang chạy. [Sessions::respond_input](../../../../crates/engine/src/sessions.rs#L2989) lấy resolver khỏi map rồi gửi câu trả lời. [PendingInput](../../../../crates/engine/src/sessions.rs#L43) giữ turn_gen, tx và url. Chưa lưu loại yêu cầu.
4. Nếu không có resolver, doc host tìm bản Input chưa giải quyết trong lịch sử. [Nhánh phục hồi](../../../../crates/engine/src/doc_host.rs#L7488) có thể đóng yêu cầu không trả lời hoặc dựng prompt từ answers để chạy tiếp. Cần chặn đúng trước cả hai tác động này.

[is_approval](../../../../crates/proto/src/agent.rs#L1010) hiện nhận diện một câu hỏi có header bắt đầu bằng Approve và hai lựa chọn Yes, No. Đây là dấu hiệu tương thích dữ liệu cũ. Không đủ cơ sở lấy kết quả false làm bằng chứng cho phép agent trả lời.

## Thay đổi đề xuất theo thứ tự

**A. Gắn loại yêu cầu từ adapter.** Phân biệt Question, Approval, tương tác đăng nhập và Unknown. Ưu tiên tín hiệu có kiểu do provider cung cấp. Nếu adapter làm mất thông tin trước InputRequested, cần giữ từ điểm chuyển đổi đó. Gắn loại vào pending trong bộ nhớ ở [điểm đăng ký](../../../../crates/engine/src/sessions.rs#L1851). Chỉ lưu metadata cần thiết để phục hồi, không lưu URL đăng nhập nhạy cảm.

**B. Mang nguồn lệnh tới nơi thực thi.** Xác định được người dùng, agent, plugin hoặc chưa rõ từ ngữ cảnh tin cậy. Không lấy danh tính do model tự điền. Truy vết đường UI, voice, RPC cũ, plugin và lệnh từ máy khác. Nếu chưa giữ được nguồn người dùng qua một đường truyền, phải giải quyết tương thích trước khi bật policy trên đường đó. Không mặc định nguồn trống là người dùng.

**C. Kiểm tra và nhận quyền xử lý trong cùng thao tác.** So khớp chat, requestId, thế hệ lượt và loại yêu cầu với caller trước khi remove resolver. Sau khi nhận quyền xử lý, thả lock rồi mới phát sự kiện. Phân biệt applied, denied, stale và missing. Chỉ trường hợp thiếu resolver mới xem xét phục hồi. Nếu denied rơi vào nhánh fallback, agent bị từ chối vẫn có thể làm thay đổi trạng thái.

**D. Phục hồi.** Kiểm tra lại nguồn, loại và trạng thái chưa giải quyết trên dữ liệu lưu. Thiếu loại đáng tin thì chuyển người dùng đối với thao tác nhạy cảm. Một request đã được xử lý hoặc hết hạn không được dựng lại thành prompt. Giữ đường người dùng trả lời thủ công khi provider cũ chưa có metadata.

## Tiêu chí kiểm thử bổ sung

| Ca | Thao tác | Quan sát bắt buộc |
|---|---|---|
| Q27a | Request đổi giữa lúc agent đọc và gửi | Từ chối request cũ, request mới còn nguyên |
| Q27b | Hai người cùng trả lời một request | Chỉ một resolution và tối đa một lượt tiếp tục |
| Q28a | Agent full access xử lý approval | Không gửi answers, không remove resolver, không phát InputResolved |
| Q28b | Agent trả lời Yes cho câu hỏi thông tin có kiểu rõ ràng | Không chặn vì chữ Yes nếu caller đủ quyền |
| Q28c | Approval dùng nhãn đã dịch, provider cũ hoặc không có metadata | Không tự cấp quyền, người dùng vẫn xử lý được |
| Q28d | Mất resolver sau restart | Kiểm tra quyền trước khi resolve_input hoặc tạo prompt phục hồi |
| Q28e | Plugin, alias cũ, CLI, MCP và máy khác | Cùng chính sách khi có cùng nguồn và quyền, ghi rõ đường chưa xác định được nguồn |

Đây là đề xuất thay đổi policy. Chưa xác minh mọi adapter, đường voice và cách giữ danh tính qua thiết bị. Test về wake của parent không thay thế test từ điểm nhận lệnh đến lúc resolver được dùng.
