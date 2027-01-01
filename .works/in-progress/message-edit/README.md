# Sửa tin nhắn đã gửi

> **Trạng thái:** thiết kế xong, chưa bắt đầu code · **Cập nhật:** 01/01/2027 · **Nhánh đích:** `master` của fork

Người dùng sửa một tin đã gửi và chạy lại từ đó. Tin cũ cùng mọi tin phía sau bị thay, và agent không còn nhớ phần đã bỏ.

| Cần | Đọc |
|---|---|
| Người dùng thấy gì | [product.md](product.md) |
| Cắt lịch sử an toàn thế nào | [design.md](design.md) |
| Làm gì, theo thứ tự nào, thế nào là xong | [plan.md](plan.md) |
| Nối phiên provider, checkpoint, biên nhận gửi | [provider-session.md](../agent-orchestration/chat/provider-session.md) |

## Tiến độ

| Phần | Trạng thái |
|---|---|
| Side chat và Branch | [Xong ở #22](../../done/side-chat-branch.md) |
| Phiên mới nhận lịch sử khi không nối được | Xong ở #22 |
| A. Nền phiên | Chưa bắt đầu |
| B. Sửa tin nhắn | Chưa bắt đầu. Mới giữ tên RPC `EditMessage` và chặn agent gọi |
| Mobile | Để sau |

**Bước tiếp theo:** A1, bật lại việc ghi checkpoint. Nên xong trước bản phát hành đầu tiên của fork.
