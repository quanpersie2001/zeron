# Task và WorkLedger

[Trang chính](../README.md) · [Workflow](workflows.md) · [Kiến trúc đề xuất](architecture.md) · [Kiểm chứng](acceptance.md)

## Phạm vi đã chốt

Task giúp agent **tiếp tục đúng việc sau khi lịch sử bị tóm tắt** và giúp **nhiều chat cùng đọc, cập nhật và bàn giao một công việc**. WorkLedger là lịch sử những thay đổi đáng nhớ của Task. Người dùng không cần tạo hoặc quản lý một sổ riêng.

Dùng Task khi người dùng yêu cầu hoặc khi có thông tin dễ thất lạc qua nhiều lượt hay nhiều chat. Một chat có thể dùng Task một mình. Nếu chỉ cần nhớ các bước ngắn trong lượt hiện tại, dùng Todo của provider. Giao một việc cho child vẫn có thể diễn ra độc lập với Task.

Trang này là chuẩn về nội dung và hành vi của Task. Tên trường trong ví dụ phục vụ thảo luận. Cách lưu, đồng bộ, phát hiện compact và đưa ngữ cảnh về từng provider vẫn cần kiểm chứng.

## Nội dung cần giữ

| Thành phần | Trường | Quy ước |
|---|---|---|
| Task | `title`, `goal` | Chỉ hai trường này bắt buộc khi tạo. Goal mô tả kết quả cần đạt. |
| Bối cảnh | `doneWhen[]`, `context`, `now` | Điều kiện hoàn thành, phạm vi và việc cần tiếp tục. Có thông tin thì ghi. |
| Trạng thái Task | `status` | `open`, `done` hoặc `cancelled`. Mặc định mở. |
| Item | `text`, `detail`, `check`, `status`, `outcome` | Cần nội dung khi thêm mục. Trạng thái gồm `open`, `doing`, `done`, `dropped`. Mục có ID ổn định và có thể liên kết chat xử lý. |
| Note | `kind`, `text`, `why`, `source` | Cần loại và nội dung khi thêm ghi chú. Lưu lý do và nguồn khi có. |

Engine quản lý ID, tác giả, thời gian và liên kết với project hoặc chat. Ví dụ dùng `workId` cho Task để phân biệt với `taskId` của DelegatedTask hiện có. Một finding cần xử lý là một item. Nếu chỉ ghi nhận thông tin thì dùng note.

### Ghi chú và lịch sử

- `instruction` giữ nguyên lời người dùng và trỏ tới tin gốc bằng `source: {chat, message}` khi có nguồn. Tách phần diễn giải của agent khỏi lời gốc.
- `decision` ghi lựa chọn và lý do. Khi đổi ý, thêm ghi chú mới và liên kết với ghi chú bị thay thế. Giữ nội dung cũ để giải thích diễn biến.
- `failed` ghi cách đã thử và vì sao thất bại, giúp agent sau tránh thử lại trong cùng điều kiện.
- `observation` ghi dữ kiện có ích cho bước tiếp theo.

Nếu bỏ một item, dùng `dropped` và ghi lý do vào `outcome`. Khi agent sửa `goal` hoặc `doneWhen`, hiển thị nội dung trước và sau cho người dùng. Mỗi chat chỉ cập nhật phần liên quan đến việc mình làm.

## Ví dụ tại thời điểm bàn giao

Hai chat đã sửa xong hai lỗi. Công việc chung vẫn mở vì cần kiểm tra lại. Người kiểm tra đọc được ngay phần nào đã thử và phần nào còn thiếu.

```json
{
  "workId": "W7",
  "title": "Giữ kết quả child",
  "goal": "Parent nhận đủ kết quả khi nhắn tiếp hoặc khởi động lại.",
  "doneWhen": [
    "Giao việc tiếp trước khi parent đọc vẫn nhận được câu trả lời cũ.",
    "Sau tám lần gửi lỗi và một lần restart, kết quả vẫn đến parent."
  ],
  "context": "Giữ tương thích với dữ liệu delegation đang lưu.",
  "now": "Cả hai bản sửa đã sẵn sàng. Kiểm tra lại F-01 và thử restart cho F-02.",
  "status": "open",
  "items": [
    {
      "id": "F-01",
      "text": "Sửa lỗi mất kết quả khi nhắn tiếp",
      "status": "done",
      "chat": "A",
      "outcome": "Đã sửa. Test follow-up khi parent bận đã đạt."
    },
    {
      "id": "F-02",
      "text": "Sửa lỗi ghi đã nhận khi gửi thất bại",
      "detail": "Lỗi xuất hiện sau lần gửi thứ tám.",
      "check": "Gây tám lỗi giao kết quả, restart rồi khôi phục kết nối.",
      "status": "done",
      "chat": "B",
      "outcome": "Đã sửa. Mới thử retry trong cùng tiến trình."
    }
  ],
  "notes": [
    {"kind": "instruction", "text": "Mỗi lúc chỉ chạy một bản build", "source": {"chat": "P", "message": "m9"}},
    {"kind": "failed", "text": "Tăng giới hạn retry lên 16", "why": "Lỗi vẫn xuất hiện ở lần cuối."}
  ]
}
```

Trong ví dụ, hai item mô tả việc sửa. Nếu item bao gồm cả kiểm tra sau restart, giữ nó ở `doing` đến khi kiểm tra xong. Căn cứ vào nội dung mục để hiểu `done`. Không suy ra trạng thái Task bằng cách đếm item hoặc child đã kết thúc.

## Bốn tool đề xuất

| Tool | Mục đích |
|---|---|
| `create_task` | Tạo hồ sơ từ mục tiêu và thông tin đã biết. |
| `list_tasks` | Tìm Task theo tên, project và trạng thái trong phạm vi được phép. |
| `read_task` | Đọc mục tiêu, việc còn lại, kết quả và ghi chú để tiếp tục. |
| `update_task` | Cập nhật phần thay đổi, thêm ghi chú, ghi kết quả hoặc đổi trạng thái. |

Child trả lời tự do. Nếu có Assignment gắn Task, engine có thể liên kết lời cuối với lần giao việc. Nếu thiếu lời cuối, báo rõ và giữ đường dẫn chat. Không tự đánh dấu lỗi nghiệp vụ hoặc tự đóng Task. Khi còn việc chạy, cảnh báo trước khi đóng. Đóng Task không tự dừng chat.

## Giới hạn phạm vi

Kết quả kiểm tra, commit hoặc đường dẫn có thể viết trong `outcome` hoặc Note khi hữu ích. Không yêu cầu trường riêng cho bằng chứng hay phiên bản, kho lưu artifact, quy tắc giữ dữ liệu riêng, vai trò cố định, mẫu nộp bài hoặc bước phê duyệt. Review trong ví dụ là cách các chat phân công công việc.
