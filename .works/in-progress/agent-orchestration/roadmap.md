# Lộ trình đề xuất

[Trang chính](README.md) · [Bộ đo](evaluations/architecture.md)

Mỗi hàng là phạm vi để bàn và tách PR khi triển khai. Số thứ tự không phải số PR GitHub. Có thể làm thử nghiệm compact song song với sửa lỗi giao việc.

**Đã merge trên origin/master** · Đối chiếu [4d9625b04](https://github.com/quanpersie2001/zeron/commit/4d9625b04) ngày 01/01/2027.

- [Glossary #25](../../done/glossary.md) · `06cea1a28` chuẩn hóa Chat, Child chat và Harness trên desktop, template, iOS và Android.
- [Take over #26](../../done/take-over.md) · `ddb69a3f1` thêm `take_over_children` qua MCP và RPC. [Test delegation](https://github.com/quanpersie2001/zeron/blob/4d9625b04/crates/engine/tests/delegation.rs#L1028) bao gồm chuyển kết quả về parent mới, follow-up, thư mục kế thừa và giới hạn quyền. [PR #27](https://github.com/quanpersie2001/zeron/pull/27) dọn bộ test.

**Tiếp theo là đợt 1.** Đối chiếu từng [rủi ro recovery](delegation/recovery.md) với test hiện có trước khi thêm regression hoặc sửa code. Xem [roadmap chung](../roadmap.md) để phối hợp với Edit và Koala.

| Đợt | Thay đổi | Điều kiện ra khỏi đợt |
|---|---|---|
| 0 · Xong | Side chat và Branch (#22), glossary (#25), Take over (#26) | Đã có trên master. Giữ test hồi quy khi đổi giao thức giao việc |
| 1 | Tái hiện 5 rủi ro và sửa lỗi đã xác nhận trong [recovery](delegation/recovery.md) | Test tái hiện trước khi sửa, chạy lại sau sửa, kiểm tra restart và quyền |
| 2 | Bộ chạy xác định, glossary lint, khoảng 40 ca đầu | Có baseline CLI/MCP, không gọi model trong CI thường |
| 3 | Reader tương thích và lọc prompt, tool mới, batch, search tiêu đề, queue | Máy cũ/mới hoạt động đúng, có trường tác giả trước khi cho sửa queue |
| 4 | Tìm nội dung tin nhắn xuyên project | Có phân trang, giới hạn quyền, giải thích được phạm vi thiếu |
| 5 | Task nhẹ, UI và khôi phục context | Thử nghiệm A và B có số liệu, không áp workflow cưỡng chế |
| 6 | Rà hồi quy thuật ngữ sau khi thêm UI mới, chỉ sửa chuỗi còn sót | Không đổi plugin key, wire name và lịch sử cũ. Rà bản dịch và template |

**Đường thử riêng cho Task.** Dựng fixture và bản đọc thủ công ngay. Kiểm chứng hook compact thật trên Claude, Codex, Pi. Nếu bộ đo không cải thiện hoặc chỉ hoạt động ở đầu lượt, báo rõ và điều chỉnh phạm vi. Chọn cách đồng bộ sau khi đo nhu cầu đọc và ghi trên nhiều máy.

## Nhánh thiết kế cho nhiều máy

Đây là thứ tự kiểm chứng đề xuất cho [hai hướng đã thống nhất](execution.md), độc lập với Task. Chưa ấn định PR hoặc lịch triển khai.

1. Mô tả điểm ghi bền, nhận diện yêu cầu lặp và phục hồi trên một máy. Dùng cùng lỗi để so sánh ledger hiện có với transactional outbox.
2. Thử hai máy có cùng commit, chỉ định đích rõ ràng. Mô phỏng mất ACK, máy giao ngủ và dừng khi offline. Đo X01, X02, X05, X06.
3. Kiểm chứng giữ chỗ và hàng đợi theo máy trước khi chọn máy tự động. Đo X03, X04 và X07.
4. Kiểm chứng chuyển phần code còn thiếu và trả kết quả riêng với retry thực thi. Đo X07, X08. Chỉ mở rộng auto khi giải thích được máy nào đã nhận việc và lý do chọn máy.

## Teleport

[Thiết kế và 12 ca kiểm chứng](teleport.md). Teleport thuộc nhánh nhiều máy. Có thể kiểm chứng chuyển quyền khi hai máy đã có cùng commit, không cần chờ Auto Placement, Task hoặc Board. Mỗi giai đoạn dưới đây là một mốc kiểm chứng thiết kế, chưa gán lịch phát hành.

| Mốc | Phạm vi đề xuất | Điều kiện chuyển bước |
|---|---|---|
| TP0 · Quyền chạy | Chốt nơi xác nhận chủ chat, khóa nguồn bền qua restart và từ chối lệnh cũ. Dùng hai engine giả lập | T06, T09, T10. Mất ACK không làm cả hai máy cùng chạy |
| TP1 · Chat rảnh | Chỉ định máy, cùng commit, cùng provider, top-level rảnh. Kiểm tra trước chuyển và giữ tin mới. Chặn tương tác chưa hỗ trợ | T01, T04, T07, T11. Người dùng biết lúc nào được tắt máy nguồn |
| TP2 · Code dở | Dùng Workspace Transfer của bước 4 phía trên. Bảo toàn thay đổi được chọn, kiểm tra dữ liệu nhạy cảm, xử lý truyền gián đoạn | T03, T05, T12. Không ghi đè checkout sẵn có |
| TP3 · Công việc đang chạy | Ngắt có kiểm soát, đợi việc liên quan, hỗ trợ bàn giao ngữ cảnh khi không nối được phiên | T02, T08, T11. Thử lại T06–T10 với lượt đang chạy trước khi mở rộng provider |

Ghi kết quả riêng theo từng cặp provider và hệ điều hành. Chỉ đưa lựa chọn đã được kiểm chứng vào giao diện. Lộ trình này chưa quyết định giao thức quyền chạy hoặc cách lưu trạng thái.

## Phạm vi và phát hành

**Hạng mục để sau.** Output schema, workflow tự động, lịch chạy, giao việc nhiều tầng, Ticket/Board và profile nâng cao. Mỗi mục cần bài toán riêng. Không đưa vào migration chung.

**Trước phát hành.** Kiểm tra /side khi chat đang bận, Branch từ mốc cũ, engine và client lệch phiên bản, hai máy, Cloud, template mặc định và Workspace Rail. Thử restart với thư mục provider tách riêng. Chat cũ có báo cáo test ở 88dc19432 nhưng không dùng báo cáo đó để chứng nhận bản mới. Tắt discovery mới khi rollback, vẫn giữ reader và dữ liệu.
