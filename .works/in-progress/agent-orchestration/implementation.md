# Từ thiết kế đến thay đổi trong code

[Trang chính](README.md) · [Lộ trình](roadmap.md) · [Phản biện](design-review.md)

Mốc đọc code `a4cea49a6`. Đây là bản đồ để bắt đầu thiết kế PR. Các tên hàm có liên kết là điểm vào hiện có. Tên trường mới và quy tắc xử lý bên dưới là đề xuất. Dùng tên symbol để tìm lại khi dòng dịch chuyển.

## Bắt đầu từ một ca thất bại

Chọn một hàng, đọc ca tương ứng trong [bộ đo](evaluations/test-cases.md), rồi viết test mô tả tác động quan sát được. Giữ thay đổi hành vi tách khỏi đổi tên API để biết nguyên nhân khi có regression.

| Ca | Điểm vào hiện tại | Thay đổi nhỏ nhất cần thử | Bằng chứng cần thu |
|---|---|---|---|
| R30 | [register](../../../crates/engine/src/delegation.rs#L162) | Phân biệt assignment cũ đang chạy với assignment đã kết thúc còn nợ kết quả | A1 và A2 đều về, đúng lượt và đúng nội dung |
| R31–32 | [deliver](../../../crates/engine/src/delegation.rs#L767), [redeliver](../../../crates/engine/src/delegation.rs#L516) | Tách giới hạn retry khỏi ACK, phân biệt lỗi đọc với không tìm thấy ID | Đếm bản tin, lượt parent và ACK riêng qua restart |
| Q27–28 | [respond_to_input](../../../crates/mcp/src/tools.rs#L2417), [agent_gate](../../../crates/engine/src/rpc/agent_gate.rs#L408) | Kiểm tra loại yêu cầu và nguồn lệnh ở điểm xử lý cuối | [Thiết kế chi tiết](delegation/approval-implementation.md), gồm cả fallback sau restart |
| D11–13 | [batch](../../../crates/mcp/src/tools.rs#L1523), [create_chat](../../../crates/mcp/src/tools.rs#L1741) | Mang chatId và giai đoạn lỗi ra ngoài trước khi thêm chống trùng | Tạo thành công, gửi lỗi, retry đúng phần tử, không tạo lại chat |
| D14–15 | [chọn harness](../../../crates/mcp/src/tools.rs#L1873), [default_harness](../../../crates/mcp/src/tools.rs#L2715) | Tách lựa chọn provider cho child khỏi mặc định top-level | So cấu hình yêu cầu, khả dụng trên máy đích và model thực chạy |
| H01–06 | [định nghĩa tool](../../../crates/mcp/src/tools.rs), [hướng dẫn parent](../../../crates/mcp/src/jsonrpc.rs) | Dùng chung handler nhưng tách ý định ở discovery | Đúng quan hệ parent, đúng wake, giữ alias |
| S17–21 | [list_chats](../../../crates/mcp/src/tools.rs#L1677), [read_chat](../../../crates/mcp/src/tools.rs#L2149) | Giữ lọc parent, thêm title query và cursor ổn định trước khi làm full-text | Không ghi nhầm đích, báo phạm vi thiếu |
| Q22–26, Q29 | [send_message](../../../crates/mcp/src/tools.rs#L2184), [QueuedMessage](../../../crates/doc/src/queue.rs#L9) | Đọc trước, lưu tác giả có nguồn xác thực trước khi cho sửa | Hai chat cùng máy, cancel và dequeue cạnh tranh, tin cũ thiếu tác giả |
| R40 | [phân loại tool](../../../crates/proto/src/delegation.rs) | Nhận biết tên mới ở reader và bộ lọc trước khi phát hành writer | Kiểm tra lịch sử đã đồng bộ bằng cả tên cũ và mới |

Trước khi mở rộng isolation, đối chiếu [đường tạo, reuse và cleanup hiện tại](environment/worktree.md) với [W01–W20](environment/verification.md). Trong prototype dùng repo tạm, tách bước lập kế hoạch khỏi bước tạo thư mục. Giữ các API cũ cho đến khi có kế hoạch chuyển đổi rõ ràng.

## Lát cắt đầu tiên · A1 đã xong, A2 vừa được giao

**Dựng test.** Dùng rig trong [delegation.rs](../../../crates/engine/tests/delegation.rs#L819). Test follow-up hiện có là điểm bắt đầu. Thêm điều kiện giữ parent bận để A1 chắc chắn đã có result nhưng chưa được chuyển. Chờ bằng tín hiệu trạng thái, tránh sleep theo thời gian máy.

1. Tạo P và child A. Giao A1. Kết thúc A1 với chuỗi chỉ xuất hiện trong reply thứ nhất. Xác nhận A1 đã settled và còn giữ parent.
2. Giao A2 cho chính A. Chụp trạng thái ngay sau register. Nếu A1 đã Disposed thì test đã tái hiện mất nghĩa vụ giao trước cả khi provider chạy A2.
3. Cho A2 trả chuỗi khác rồi nhả P. Đối chiếu từng cặp assignmentId và nội dung trong wake. Với wake all có thể chỉ có một tin mang hai kết quả.
4. Lặp lại với restart ở giữa bước 2 và 3. Thử cả hủy A2. A1 vẫn phải được giao trừ khi có hành động hủy rõ ràng bao trùm A1.

**Phạm vi sửa.** Trong vòng lặp xử lý bản cũ ở register, bảo toàn kết quả đã settled còn pending hoặc delivered. Giữ riêng quy tắc với việc cũ chưa kết thúc. Rà mọi chỗ tìm theo childId rồi chọn bản đầu vì giờ một child có thể có nhiều kết quả chưa ACK. Dừng theo assignmentId không được tác động lượt mới. Chạy thêm [ca gộp kết quả](../../../crates/engine/tests/delegation.rs#L425) và [ca chờ qua restart](../../../crates/engine/tests/delegation.rs#L618).

## Lát cắt thứ hai · ACK và retry

| Kết quả quan sát được | Hành vi đích |
|---|---|
| Giao thành công và có xác nhận theo hợp đồng | ACK đúng delivery ID |
| Parent chưa sẵn sàng | Chờ lại, không tính là đã nhận |
| Hết số lần thử khi giao lỗi | Giữ kết quả, giảm tần suất, hiện lỗi. Không tăng lượt vô hạn gây tràn bộ đếm |
| Sau restart đọc thấy ID trong lịch sử | Xác nhận mức lưu tin, kiểm tra riêng đường chạy tiếp của parent |
| Đọc thành công nhưng không có ID | Đối chiếu trước khi phát lại cùng định danh |
| Không mở hoặc đọc được kho | Trạng thái chưa biết, không cấp ID mới chỉ vì lỗi đọc |

Trong code hiện tại backoff được tra theo parent. Thử hai kết quả và một question cùng parent để phát hiện lỗi của việc này ảnh hưởng việc khác. Dùng fake clock hoặc ngưỡng thử nghiệm để ép đủ tám lỗi. Kiểm tra cả thời điểm ngay trước và ngay sau restart. Chốt phạm vi ACK theo [R1](design-review.md) trước khi đổi định dạng lưu.

## Điểm nối Task

Bản thử thủ công chỉ cần fixture W7, hai chat đóng góp và một chat đọc. Khi thêm tool, theo [bản nhẹ](task-workledger/README.md). Không tái sử dụng taskId cũ làm workId. Dùng assignmentId làm khóa nối kết quả để retry wake không nhân đôi lịch sử. Kiểm tra độc lập [quyền runner](../../../edge/src/registry-runner.ts) và [giới hạn operation](../../../edge/src/registry-core.ts) trước khi quyết định lưu qua registry. Chỉ chọn phương án đồng bộ sau bài thử nhiều máy trong [R4](design-review.md).

## Chạy lại test có sẵn

Từ root repo, chạy lần lượt. Các lệnh dưới đây dùng test đã có, chưa bao phủ mọi ca mới đề xuất.

```sh
cargo test -p zeron-engine --test delegation a_follow_up_is_a_task_of_its_own
cargo test -p zeron-engine --test delegation a_wake_lost_to_a_restart_is_sent_again
cargo test -p zeron-engine --test delegation a_question_answered_first_and_every_approval_stay_the_persons
cargo test -p zeron-mcp batches_dispatch_all_chats_before_waiting_and_keep_partial_results
cargo test -p zeron-engine --test delegation
```

Mỗi PR lưu commit gốc, test mới thất bại trước sửa, kết quả sau sửa và phạm vi chưa chạy. Khi có thay đổi dữ liệu lưu, kiểm tra đọc bản cũ và kế hoạch rollback trước khi bật tính năng.
