# Phục hồi và các lỗi ưu tiên

[Kiến trúc](../architecture.md) · [Ca kiểm thử](../evaluations/test-cases.md)

Các dấu hiệu dưới đây đến từ code và khảo sát trước. Cần tái hiện bằng regression test tại commit triển khai. Chưa xác nhận đã sửa.

| Rủi ro | Điểm đọc | Thử và kết quả mong muốn |
|---|---|---|
| Mất kết quả khi follow-up | [register](../../../../crates/engine/src/delegation.rs) đánh dấu bản giữ parent cũ Disposed | Giữ parent bận, kết thúc A1, gửi A2, nhả parent. Có cả hai kết quả đúng ID. |
| Báo đã nhận sau 8 lỗi | [deliver](../../../../crates/engine/src/delegation.rs) dùng tries >= MAX_WAKE_TRIES trong nhánh lỗi | Tiêm đủ 8 lỗi, restart, khôi phục kết nối. Kết quả chưa ACK vẫn còn, giao lại đúng một bản có hiệu lực. |
| Approval qua agent | [respondInput](../../../../crates/engine/src/rpc/agent_gate.rs) có nhánh kiểm tra nhãn yes và full access | Thử nhiều locale và alias. Chặn theo loại request ở engine, cho phép question hợp lệ. |
| Tạo chat xong, gửi lỗi | [create_chat](../../../../crates/mcp/src/tools.rs) có nhiều bước ghi | Ngắt sau bước tạo. Lỗi trả chatId, stage và trạng thái gửi. Thử lại cùng request_id không tạo child thứ hai. |
| Chọn nhầm provider | [default_harness](../../../../crates/mcp/src/tools.rs) chọn từ máy đích | Parent dùng Codex, máy đích có nhiều provider. Kiểm tra cả mặc định, chỉ định tường minh và khi provider thiếu. |

## Sau restart

1. Nạp các assignment chưa giải quyết, bao gồm kết quả đã xong nhưng chưa ACK. Phân biệt không đọc được kho với kho trống.
2. So khớp child, message và mốc lượt. Thiết bị offline giữ trạng thái chưa biết. Không lấy final reply mới nhất của một lượt khác.
3. Với lần chuyển dang dở, tra dấu nhận rồi mới thử lại cùng định danh. Nếu không xác định được thì hiện cần đối chiếu. Không chạy lại prompt chỉ để tái tạo reply.
4. Backoff có giới hạn tốc độ. Vượt ngưỡng thì giữ bản ghi, hiển thị lỗi và cho thử lại. Không đổi sang ACK vì đã hết lượt thử.
5. Đối chiếu liên kết Task và các yêu cầu bị dừng. Tránh hồi sinh việc đã hủy. Nếu ghi state thất bại, báo chưa lưu trước khi kết luận có thể phục hồi.

**Ca lịch sử PR #22.** Chat trước ghi nhận một lần child quay về sau restart nhưng Codex ở parent báo active writer. Thử lại bằng thư mục provider riêng, bảo đảm tiến trình cũ kết thúc và so sánh baseline. Chưa đủ căn cứ quy nguyên nhân cho PR.

## Khi máy đích đã chạy nhưng parent chưa ghi được liên kết

1. Giữ định danh logic trước khi gửi. Phân biệt dispatch chưa biết kết quả với bị từ chối chắc chắn. Sau timeout, kiểm tra máy đích theo khóa hoặc chatId đã biết trước khi quyết định thử lại.
2. Nếu thấy child hợp lệ, nối lại đúng assignment và mốc yêu cầu. Nếu không xác định được, hiển thị cần đối chiếu. Không suy từ thiếu bản ghi cục bộ rằng máy kia chưa chạy.
3. Nếu có lệnh hủy rõ ràng trong lúc mất kết nối, giữ yêu cầu dừng chưa giao. Khi kết nối lại kiểm tra đích, lượt và quyền một lần nữa. Không dừng lượt mới hay xóa queue không liên quan. Wait timeout không tự hủy.
4. Khi kết quả đã lưu nhưng thông báo chưa gửi, phục hồi bằng ID kết quả và delivery. Nếu Task cần thông báo riêng, lưu dấu còn phải gửi cùng thay đổi hoặc có phép đối chiếu dựng lại được sau khi prune assignment. Tránh tạo hai wake cho cùng một sự kiện.

Kiểm thử bằng cách ngắt mạng sau remote launch, sau lưu kết quả và trước ACK. Lặp khi parent idle, đang chạy và đang chờ người dùng. Kiểm riêng việc host nhận lệnh với việc parent nhận kết quả. Không tự phát lại tác động bên ngoài chỉ vì journal chưa đánh dấu hoàn tất.
