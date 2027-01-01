# Thiết kế

[← README](README.md) · Tìm phiên, lịch sử, biên nhận gửi: [provider-session.md](../agent-orchestration/chat/provider-session.md)

## Luật không được vỡ

1. Tại mọi thời điểm tắt máy: hoặc hội thoại còn nguyên, hoặc đã cắt với đúng một tin thay thế.
2. Chat đã sửa chỉ nối phiên gắn với thế hệ lịch sử hiện tại.
3. Không tin nào của người dùng bị bỏ âm thầm.
4. Agent không gọi được `EditMessage`.

## RPC `EditMessage`

```jsonc
{
  "chatId": "…",
  "entryId": "…",          // tin bị sửa
  "expectedTailId": "…",   // tin cuối client đang thấy
  "newMessageId": "…",     // client sinh, là khóa chống lặp
  "request": { /* RunRequest */ },
  "stopRunning": false     // true khi bấm "Dừng và sửa"
}
```

| Kết quả | Client làm gì |
|---|---|
| `ok` | Xóa trạng thái sửa |
| `changed` | Giữ nội dung, tải lại hội thoại |
| `busy` | Hiện "Dừng và sửa" |
| `queued` | Yêu cầu gửi hoặc bỏ tin trong hàng đợi |
| `notEditable` | Báo tin không sửa được |

Máy chủ quảng cáo `message-edit-v1` khi tính năng hoàn chỉnh. Thiếu khả năng này thì client khóa nút.

**Tin sửa được:** tin của người dùng, là `openedBy` của một lượt, nằm sau phần `Fork` cuối, không do agent hay hệ thống gửi. Engine quyết định và gửi cờ xuống giao diện.

## Các bước ở máy chủ

1. **Chống lặp.** `newMessageId` đã có trong hội thoại thì trả `ok`. Bước này đứng đầu để gửi lại yêu cầu đã thành công không làm dừng lượt mới.
2. **Kiểm tra trước.** Tin sửa được, tin cuối đúng `expectedTailId`, hàng đợi trống, tệp đính kèm đọc được. Sai thì trả về, chưa dừng gì.
3. **Dừng**, nếu đang chạy và được yêu cầu: lượt, câu hỏi đang chờ, child chat đang chạy. Chờ có giới hạn. Không dừng được thì trả `busy`.
4. **Khóa** `command_drain_lock` rồi đến khóa hàng đợi, đúng thứ tự engine đang dùng. Kiểm tra lại bước 1 và 2, và chat đã rảnh. Lượt vừa dừng có thể ghi thêm câu trả lời dở: chấp nhận tin sau `expectedTailId` nếu thuộc đúng lượt đó và không phải của người dùng, khác thế thì trả `changed`.
5. **Đóng tiến trình agent đang giữ ấm.**
6. **Cắt trong một commit Loro, lưu xuống đĩa ngay:**
   - xóa tin bị sửa và mọi tin phía sau trên danh sách thô;
   - thêm tin thay thế với ID `newMessageId` và lệnh `Run` cho nó;
   - tăng `history.generation`, ghi `history.throughEntryId` là tin cuối còn giữ (để trống nếu sửa tin đầu);
   - xóa `providerSessions`, `forkHistorySession`, `contextUsage`.
7. **Thả khóa.** Lệnh `Run` được chạy như mọi lệnh khác. `write_user_message` đã bỏ qua ID có sẵn.

Bước 6 cần một hàm mới trong `zeron-doc`, vì các hàm ghi hiện có tự commit từng cái. Không có khóa `history` nghĩa là thế hệ 0: chat chưa từng sửa và chạy như hiện nay.

| Tắt máy | Khi mở lại |
|---|---|
| Trước bước 6 | Hội thoại nguyên bản. Lượt đang chạy có thể đã dừng |
| Sau bước 6 | Đã cắt, có một tin thay thế. Tin đó được chạy hoặc phục hồi theo [biên nhận gửi](../agent-orchestration/chat/provider-session.md#biên-nhận-gửi) |

## Kết quả của child chat

**Kết quả của việc mà lượt giao không còn trong hội thoại thì bị bỏ** (`Disposed`). Kiểm tra lúc sắp đánh thức chat cha, trong khi giữ khóa hàng đợi, và lúc `redeliver` xét lại khi khởi động. Không ghi gì trước khi cắt, nên sửa thất bại không để lại dấu vết.

Đây là **ngoại lệ có chủ ý** của luật "kết quả chưa nhận thì không được mất" trong [phục hồi giao việc](../agent-orchestration/delegation/recovery.md): người dùng đã xóa chính yêu cầu sinh ra việc đó. Child chat và câu trả lời của nó vẫn đọc được. Khi sửa phần giữ kết quả và ACK bên đó, chừa ngoại lệ này.

## Tin và lệnh gửi muộn

`basedOn.turnId` là tin cuối người gửi nhìn thấy lúc soạn. Ở chat đã sửa, `turnId` không còn trong hội thoại nghĩa là nó đã bị cắt.

| Loại, khi dựa trên phần đã cắt | Xử lý |
|---|---|
| `Run`, `Steer`, tin trong hàng đợi | Vào hàng đợi với `review: "historyChanged"`, giữ nội dung và tệp. Chặn các tin phía sau |
| `Interrupt`, `RespondInput` | Bỏ qua, ghi `Superseded` |
| Không có `basedOn` (client cũ) | Như tin kế tiếp bình thường |

- Một hàm quyết định dùng chung cho lệnh trực tiếp, lệnh chuyển tiếp và tin đang giữ được thả. Hiện `Interrupt` có `turnId` không tìm thấy vẫn được thực hiện, nên sẽ dừng nhầm lượt mới.
- `basedOn` phải ghi lúc soạn. Tin đang giữ (`HeldSend`) hiện ghi lúc được thả.
- `QueuedMessage` thêm hai trường tùy chọn `basedOn` và `review`. Không mượn cổng `ReviewRequired`, vì cổng đó đòi mã phiên sửa không có ở đây.

## Desktop

Trạng thái sửa thuộc về từng chat và chỉ ở máy đang dùng: rảnh → đang sửa → đang gửi → rảnh. Gửi gặp `changed` hoặc lỗi thì trở về đang sửa, giữ nội dung.

- Khôi phục tệp, trích dẫn và nhắc tên bằng đúng đường giải mã đang dùng để vẽ tin.
- Làm mờ tin phía sau bằng trạng thái sống, không dựng lại danh sách.
- Áp dụng cho cả ba giao diện: mặc định, Zeron V2, Workspace Rail. File trong `templates/` là bản chép, sửa bản gốc không tự áp dụng.

## Đồng bộ

Xóa ở đây là bỏ khỏi hội thoại, không phải xóa an toàn: Loro vẫn giữ lịch sử thao tác. Các bộ đệm phải chịu được danh sách tin ngắn lại: đọc phần đuôi khi mở chat, vị trí cuộn, transcript ở client, bộ dựng lại doc.

## Vì sao chọn cách này

| Chọn | Thay vì | Lý do |
|---|---|---|
| Xóa hẳn đoạn cuối | Đánh dấu ẩn | Chỉ máy chủ ghi danh sách tin nên xóa hội tụ an toàn. Đánh dấu ẩn buộc sửa mọi nơi đọc |
| Thế hệ lịch sử | Dọn phiên cũ ở từng nơi | Dọn sót một nơi thì phiên cũ quay lại sau khi khởi động |
| Biên nhận gửi cho mọi tin | Nhật ký riêng cho sửa tin | Tin thường cũng có lỗ hổng này. Một bản ghi quyết định rõ ai phục hồi |
| Không đụng file | Khôi phục file | Nhiều chat dùng chung thư mục |
