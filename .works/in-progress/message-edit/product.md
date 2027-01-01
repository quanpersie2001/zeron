# Người dùng thấy gì

[← README](README.md)

## Luồng chính

1. **Bấm bút chì** ở tin của mình. Nội dung và tệp đính kèm trở lại ô nhập, bản đang soạn được cất đi. Các tin từ đó trở xuống mờ đi, kèm dòng: *"Gửi sẽ thay tin này và mọi tin phía sau. File không thay đổi."*
2. **Esc hoặc nút hủy:** bản đang soạn trở lại, không mất gì.
3. **Gửi:** tin cũ và mọi tin phía sau biến mất, tin mới chạy với model và cài đặt đang chọn.

Chuyển sang chat khác rồi quay lại, nội dung đang sửa vẫn còn.

## Khi chưa gửi ngay được

| Tình huống | Hành vi |
|---|---|
| Chat hoặc child chat đang chạy | Nút gửi thành **Dừng và sửa**: dừng tất cả rồi mới cắt. Không sửa được vì lý do khác thì không dừng gì |
| Còn tin trong hàng đợi | Yêu cầu gửi hoặc bỏ trước. Không tự xóa |
| Hội thoại đã đổi từ máy khác | Giữ nội dung đang sửa, báo lại, yêu cầu chọn lại nếu tin gốc không còn |
| Máy chạy chat offline hoặc dùng bản cũ | Nút bị khóa, nói lý do, giữ nội dung |

## Không có bút chì ở

- Tin chen giữa một lượt.
- Tin do agent khác gửi, tin báo kết quả của child chat.
- Phần lịch sử chép sang từ chat khác.

## Sau khi sửa

- File trong thư mục giữ nguyên.
- Side chat, Branch và child chat đã tạo trước đó vẫn còn và đọc được.
- Kết quả của việc do phần đã xóa giao không đánh thức chat nữa.
- Tin gửi muộn từ máy khác mà dựa trên phần đã xóa không tự chạy. Nó nằm trong hàng đợi, có câu giải thích và ba lựa chọn: gửi, sửa, bỏ.
- Không có hoàn tác. Muốn giữ bản cũ thì Branch trước.

## Chữ hiển thị

| Chỗ | Tiếng Anh |
|---|---|
| Bút chì | Edit message |
| Cảnh báo | Sending replaces this message and everything after it. Files won't change. |
| Khi đang chạy | Stop and edit |

## Ngoài phạm vi

Khôi phục file, hoàn tác, sửa tin chen giữa lượt.
