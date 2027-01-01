# Kiến trúc điều phối

[Trang chính](README.md) · [Quyết định](decisions.md)

## Thực thi cục bộ và phân tán

Cùng một Assignment có thể chạy trên máy hiện tại hoặc thiết bị khác. Engine điều phối phải giữ đủ thông tin để phục hồi phần dở dang. Máy đích xác nhận quyền, khả năng và chỗ trống ngay trước khi thực hiện. Xem [luồng nhiều máy và các điểm ngắt X01–X08](execution.md). Hướng này áp dụng cả khi không có Task.

Với [Teleport](teleport.md), đơn vị chuyển là chat hiện có. Máy đích chuẩn bị workspace và ngữ cảnh trước khi nhận quyền. Các đường lấy queue, nhận wake, tự phục hồi và mở lượt mới đều phải tôn trọng cùng một quyết định chuyển quyền.

## Thành phần và ranh giới

```text
Desktop / mobile                 Agent qua CLI hoặc MCP
        │                                  │
        └─────────── lệnh và truy vấn ──────┘
                            │
              Engine xác thực và định tuyến
               ├── Chat, project, device, checkout
               ├── Turn, provider session, hàng đợi
               ├── Assignment, delivery, wake
               └── Task và WorkLedger khi được gắn
                            │
                  Provider adapter / máy đích
```

Không tạo một runtime thứ hai để chạy Task. Chat giữ lịch sử. Provider chạy turn. Supervisor trên máy parent theo dõi Assignment. Task giữ phần thông tin cần tiếp tục qua nhiều lượt. Màn hình kết hợp các nguồn bằng ID và cho biết dữ liệu còn mới đến đâu.

| Trách nhiệm | Điểm đối chiếu ở checkout | Thay đổi dự kiến |
|---|---|---|
| Tool discovery, mặc định và batch | [tools.rs](../../../crates/mcp/src/tools.rs) · [delegation tools](../../../crates/mcp/src/tools/delegation.rs) | Tách ý định, trả lỗi theo phần tử, giữ alias |
| Hướng dẫn và CLI | [jsonrpc.rs](../../../crates/mcp/src/jsonrpc.rs) · [cli.rs](../../../crates/mcp/src/cli.rs) | Dùng chung mô tả, kiểm tra bản bị cắt ngắn |
| Kiểm tra quyền | [agent_gate.rs](../../../crates/engine/src/rpc/agent_gate.rs) | Kiểm tra loại pending request thật và tác giả tin |
| Theo dõi child | [engine delegation](../../../crates/engine/src/delegation.rs) · [proto](../../../crates/proto/src/delegation.rs) | Bảo toàn kết quả qua follow-up và retry |
| Chạy agent | [sessions](../../../crates/engine/src/sessions.rs) | Truyền provider, giới hạn quyền, tín hiệu compact |
| Kiểm thử | [delegation tests](../../../crates/engine/tests/delegation.rs) | Thêm ca restart, replay, lỗi từng phần |
| Task tùy chọn | [Thiết kế module](task-workledger/architecture.md) | Nối bằng assignmentId, không chép transcript |

## Một vòng điều phối xuyên project

1. Parent P đang ở project API tìm chat “Auth” thuộc project Web. Danh sách trả hai kết quả cùng tên. P xác định chat theo project, device và ID, đọc mốc gần nhất.
2. Người dùng muốn hai đánh giá độc lập. P giao một batch gồm A ở API và B ở Web. Mỗi mục có chỉ dẫn, đích, request_id riêng. Nếu cần theo dõi lâu dài thì gắn cùng W7.
3. Engine kiểm tra quyền và khả năng của từng đích. A đã bắt đầu. B tạo được chat nhưng gửi lỗi. Trả ID của B, giữ A chạy. Retry đúng mục B sau khi đối chiếu.
4. A hỏi cần dùng fixture nào. P trả lời nếu biết. B xin quyền thực thi lệnh thì chuyển người dùng. P làm các việc độc lập rồi kết thúc lượt để nhận wake.
5. B hoàn thành trước khi A. Nếu chọn gom cả nhóm, giữ B đến khi nhóm kết thúc. Không trì hoãn câu hỏi khiến A bị chặn. Nếu cần sửa thêm ở B, tạo lần giao mới mà giữ kết quả cũ.
6. Khi P tiếp tục, đối chiếu từng assignment với kết quả, lỗi và phần chưa trả lời. Nếu có Task, liên kết các kết quả vào W7. Một reviewer vào sau có thể đọc những mục còn mở mà không cần nhận lại wake của P.

## Nơi chạy và danh tính

[Placement](environment/placement.md) trả lời chat đang thao tác trên tập file nào. Assignment xác định đường báo kết quả. Task cho biết các chat đang phối hợp về mục tiêu gì. Ba quan hệ có thể thay đổi độc lập. Dùng chatId xuyên suốt, không thêm một lớp map ID cho sidebar.

Tách hai phạm vi retry. Cùng request_id ở [tool giao việc](tools/schemas.md) giúp tránh tạo trùng chat. Ở máy đích, [reservation worktree](environment/worktree.md) bảo vệ thao tác Git qua các lần phát lại lệnh. Không suy rằng một khóa đã xử lý cả hai. Khóa worktree có chính sách giữ riêng.

## Biên nhất quán

Không giả định có transaction duy nhất trải qua tạo chat, chạy provider, lưu assignment và cập nhật Task trên nhiều máy. Mỗi bước cần ID đối chiếu và phản hồi về phần đã xảy ra. Khi kết quả đến trước liên kết Task, giữ kết quả theo assignment và cho phép nối lại sau. Nếu Task không khả dụng, báo rõ phần chưa liên kết. Khi người gọi yêu cầu phải gắn Task, kiểm tra hỗ trợ trước khi khởi chạy.

Một chatId có thể có nhiều turn, nhiều assignment và nhiều provider session nối tiếp. Assignment tham chiếu chat cha, lượt giao, chat con, tin nhắn và máy đích. Delivery có ID riêng để chống nhận trùng. Task có thể đi qua nhiều project. Không dùng tiêu đề, tên nhánh hoặc thứ tự hiển thị làm khóa.
