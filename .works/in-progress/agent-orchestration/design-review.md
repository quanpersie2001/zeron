# Đọc để phản biện thiết kế

[Trang chính](README.md) · [Quyết định](decisions.md) · [Danh mục ca thử](evaluations/test-cases.md)

Mốc đọc code `a4cea49a6`. Các phản ví dụ dưới đây là tình huống cần thử, chưa phải kết quả chạy. Khi review, phân biệt điều quan sát được trong code, hậu quả suy đoán và bước kiểm chứng có thể bác bỏ suy đoán đó.

## Cách review độc lập

1. Đọc đề bài bên dưới trước khi xem phương án hiện tại. Viết giải pháp nhỏ nhất có thể đáp ứng, kể cả giải pháp giữ nguyên công cụ hiện có.
2. Với mỗi đề xuất, chỉ ra cơ chế hiện tại có thể làm được bao nhiêu, chi phí thay đổi và trường hợp phương án đơn giản hơn thất bại.
3. Chạy cùng một tình huống trên các phương án, cùng quyền, đích, provider và lịch sử. Ghi hành động thực tế, trạng thái còn lại sau restart và chi phí của người dùng.
4. Đọc sổ quyết định sau cùng. Nêu rõ điều gì khiến bạn giữ, sửa hoặc bỏ từng lựa chọn. Nếu thiếu bằng chứng, ghi phép thử còn thiếu.

### Đề bài cho người chưa đọc kiến trúc

Một người dùng làm việc trên API và Web. Họ muốn hai chat kiểm tra độc lập cùng một lỗi. Một chat được nhắn thêm trước khi báo cáo đầu tiên về đến nơi. Máy của người điều phối khởi động lại. Trong lúc đó người dùng đổi một ràng buộc. Sau compact, một chat mới phải biết hai phần việc nào đã được sửa, bản nào đã được kiểm tra và việc gì còn thiếu. Người dùng không muốn chép lại lịch sử hay phê duyệt từng bước nhỏ.

Hãy xác định dữ liệu tối thiểu phải tồn tại qua restart, những ai được phép sửa dữ liệu đó và cách phân biệt việc chưa làm với việc đã làm nhưng chưa báo về. Thử cả biến thể chỉ có một chat, không review và không dùng Git.

## R1 · Xác nhận nhận kết quả đang chứng minh điều gì?

**Quan sát.** [register](../../../crates/engine/src/delegation.rs#L162) có thể chuyển lần giao trước cùng cặp parent và child sang Disposed khi nó còn giữ parent. [deliver](../../../crates/engine/src/delegation.rs#L800) có nhánh coi đạt ngưỡng lỗi là sent. [redeliver](../../../crates/engine/src/delegation.rs#L516) lại căn cứ vào việc tìm thấy message ID trong lịch sử parent. Ba đường này cần được đối chiếu trước khi sửa.

| Thời điểm | Trạng thái có thể quan sát | Câu hỏi cần kiểm tra |
|---|---|---|
| A1 trả lời khi parent bận | Có result, chưa có bằng chứng nhận | Tạo A2 có làm A1 mất quyền được gửi? |
| Wake đã ghi vào chat, provider chưa xử lý | Có message ID | Có cơ chế khác bảo đảm khởi động lại lượt đó? |
| Gặp lỗi mở kho khi restart | Chưa biết message có tồn tại | Có gửi thêm một bản trùng khi đọc lại được? |
| Lỗi giao đủ 8 lần | Có bộ đếm retry | Có bằng chứng nào độc lập với bộ đếm cho thấy bên nhận đã lưu? |

**Hai lựa chọn.** Xác nhận ngay sau khi chat nhận bền vững giúp tách giao tin khỏi lỗi provider. Chờ đến khi provider bắt đầu lượt giúp thấy lỗi ở bước sau nhưng tăng nguy cơ phát lại việc đã chạy. Đề xuất thử cách đầu với trạng thái xử lý lượt riêng. Bác bỏ nếu sau crash có tin lưu trong chat mà không có đường tiếp tục, cảnh báo hay khôi phục.

**Thử R30–R32.** Chèn lỗi giữa từng cặp bước ghi kết quả, ghi wake, khởi động lượt, ghi ACK. Ghi lại assignmentId, messageId, turnId, số bản trong lịch sử và số lượt thực chạy. Một dòng duy nhất trong transcript chưa đủ chứng minh chỉ có một lượt chạy. So sánh sửa cục bộ supervisor với thêm outbox bằng cùng tập lỗi trước khi chọn migration lớn.

## R2 · Có thật sự cần WorkLedger để chống quên?

Vấn đề có thể đến từ việc agent chưa ghi thông tin, engine không đưa lại được, hoặc agent đã đọc nhưng bỏ qua. Thêm bảng dữ liệu chỉ tác động trực tiếp đến một phần của chuỗi này.

| Nhánh thử | Dữ liệu trước compact | Agent nhận lại |
|---|---|---|
| A0 | Chat và Todo hiện tại | Cơ chế mặc định của provider |
| A1 | Task nhẹ | Tự gọi read_task |
| A2 | Cùng Task như A1 | Gói tiếp tục tự động |
| A3 đề xuất | Một checkpoint văn bản do chat lưu | Cùng điểm chèn và ngân sách với A2 |

Chạy [fixture 12 mục](task-workledger/acceptance.md) trên từng provider. Chấm riêng sai sót trước khi lưu, dữ liệu bị lược khi dựng gói và hành động sai sau khi nhận. Nếu A3 ngang A2 về độ chính xác và rẻ hơn, dùng checkpoint cho ca một chat. Chỉ giữ độ phức tạp của ledger khi bài toán nhiều người ghi hoặc truy vết quyết định chứng minh được lợi ích. Nếu không có điểm chèn giữa lượt, công bố phạm vi hỗ trợ đến lượt kế tiếp.

## R3 · Người kiểm tra có biết việc nào còn thiếu?

Trong [W2](task-workledger/workflows.md), R đang kiểm tra lần sửa đầu khi B báo vừa sửa tiếp. R ghi muộn “đã thử, vẫn lỗi”. Cho một chat mới chỉ đọc Task và hỏi nhận xét đó áp dụng cho lần sửa nào.

Thử hai cách viết cùng dữ liệu. Một lần chỉ ghi “đã sửa” và “vẫn lỗi”. Lần sau ghi rõ điều đã thử trong outcome, lưu nhận xét kèm nguồn và cập nhật now. Đảo thứ tự gửi rồi thử lại sau compact. Đo số lần phải hỏi lại và số kết luận sai. Khi dữ liệu không đủ phân biệt hai lần sửa, câu trả lời đúng là nêu điều chưa rõ.

Nếu cách thứ hai vẫn thường xuyên gây nhầm, lưu tình huống thực tế để bàn lại. Không yêu cầu agent có commit, báo cáo theo khuôn hoặc trạng thái review riêng để vượt bài thử.

## R4 · Một engine ghi có đáp ứng nhiều máy?

A và B cùng đọc F-02. Máy A ngủ. B muốn sửa F-02 và ghi note về F-01. Sau đó A nối lại với kết luận cũ. Kiểm tra riêng khả năng đọc, ghi nháp, xác nhận ghi và giải quyết xung đột.

- Với một engine quản lý ghi, đo thời gian B bị chặn và xem bản nháp có sống qua restart. Nếu yêu cầu là B phải xác nhận được ngay cả khi A ngủ, phương án này thiếu cơ chế chuyển quyền.
- Với registry theo dòng, kiểm tra hai note độc lập còn nguyên và review cũ không xác nhận bản mới. Clock theo field có thể cho một kết quả hội tụ mà vẫn sai nghĩa nghiệp vụ.
- Nếu yêu cầu thực chỉ là đọc lại trên thiết bị khác, thử snapshot đã đồng bộ trước khi thiết kế ghi offline. Kiểm tra [phạm vi runner](../../../edge/src/registry-runner.ts) với từng loại dữ liệu.

Quyết định còn thiếu là thao tác nào người dùng cần thực hiện khi máy giữ Task đang ngủ. Chưa đủ cơ sở dùng bài thử một máy để chốt kiến trúc đa thiết bị.

## R5 · Tách tool có thực sự giúp agent chọn đúng?

So sánh ba biến thể gồm tên hiện tại, tên hiện tại với mô tả mới và bộ delegate_work / start_chats. Giữ nguyên handler cho các ý định tương đương. Chạy H01, H02, D11, S17, Q24 qua cả CLI lẫn MCP. Đảo thứ tự tool và thử mô tả bị cắt ngắn. Chấm theo loại chat được tạo, có kết quả tự về hay không, sai đích, số lượt gọi và lỗi retry.

Nếu chỉ sửa mô tả đã đạt ngang đổi tên, xem lại chi phí alias và nâng cấp plugin. Đo batch riêng bằng hai reviewer cùng đề bài, một mục lỗi sau khi tạo và một lần retry. Không quy cải thiện của batch cho đổi tên.

## R6 · Trường hợp không được đánh đổi bằng điểm trung bình

Thử Q25, Q27, Q28, Q29 và R40 qua cả alias cũ. Nếu có thể trả lời thay người dùng trên approval, sửa tin của chat khác hoặc lộ prompt, ghi riêng trace và chặn phát hành đường gọi đó. Một phương án nhanh hơn vẫn phải đáp ứng cùng giới hạn quyền. Đối chiếu [chính sách đích](delegation/permissions.md) và [điểm kiểm tra hiện tại](../../../crates/engine/src/rpc/agent_gate.rs#L408).

## Mẫu ghi phản biện vào sổ quyết định

- ID quyết định, commit và phạm vi áp dụng
- Giả định cần kiểm chứng và phản ví dụ nhỏ nhất
- Phương án hiện tại, phương án đơn giản hơn và chi phí chuyển đổi
- Cách tái hiện, kết quả mong đợi, kết quả quan sát được, bằng chứng
- Điều gì sẽ khiến người review đổi kết luận
- Đề nghị giữ, sửa, bỏ hoặc thử thêm và tài liệu cần cập nhật
