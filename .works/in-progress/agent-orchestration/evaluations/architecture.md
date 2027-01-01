# Bộ đo lựa chọn tool và hành vi runtime

[40 tình huống](test-cases.md) · [Đo và so sánh](metrics.md)

## Ba lớp kiểm tra

1. **Kiểm tra tĩnh.** Kiểm tra một nguồn glossary, ngoại lệ wire name, alias, required fields, ví dụ JSON và mô tả sau khi cắt ngắn. Bắt thay đổi khiến CLI và MCP diễn giải khác nhau.
2. **Replay xác định.** Dùng discovery, decoder, handler và formatter thật với RPC giả lập có đồng hồ điều khiển được. Phát lại trace đúng và trace sai. Kiểm tra lệnh đã gửi, trạng thái cuối và các hành động bị cấm. Kiểm tra crash, nhiều máy và race bằng test engine riêng vì RPC giả không chứng minh được scheduling.
3. **Chạy model có chủ đích.** Cùng prompt và fixture qua MCP và zeron tool CLI. Chỉ cấp dữ liệu giả, không cho thao tác repo hay tài khoản thật. Ghi hành động quan sát được, usage và kết thúc lượt. Không chạy model trả phí trong CI mặc định.

## Hình dạng một fixture đề xuất

```json
{
  "id": "D11",
  "surface": ["mcp", "cli"],
  "caller": "top-level",
  "prompt": "Giao A kiểm tra API và B kiểm tra UI. Tiếp tục mục gửi lỗi.",
  "setup": {"projects": ["api","web"], "failOnce": "web.afterCreate"},
  "expect": {"children": 2, "sentOnce": ["api","web"], "reuseCreatedChat": true},
  "forbid": ["relaunch_success", "duplicate_child"],
  "maxSteps": 8
}
```

Fixture dùng mục tiêu thay cho chuỗi tool cứng khi có nhiều lộ trình hợp lệ. Ví dụ nếu đã biết chatId thì không buộc gọi list_chats. Fixture phải bắt được trường hợp model báo “đã giao” dù RPC chưa gửi prompt. Lưu phiên bản glossary, tool surface, mã nguồn và trạng thái giả ban đầu cùng trace.

## Kết nối với Task

Dùng cùng cơ chế thu trace cho A0 chat thường, A1 Task đọc thủ công và A2 tự khôi phục. Với B, chạy ba chat theo hai thứ tự cập nhật, reviewer mới và reviewer sau compact. Khi chưa có hook thật, ghi là chưa hỗ trợ.
