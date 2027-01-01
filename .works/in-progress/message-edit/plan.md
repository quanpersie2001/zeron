# Kế hoạch

[← README](README.md)

Ba chặng. Chặng A có ích ngay cả khi dừng ở đó: Side chat và Branch giữ đủ ngữ cảnh khi chat dài, và tin không bị rơi khi máy tắt. Teleport dùng lại chặng A.

## A. Nền phiên

Thiết kế: [provider-session.md](../agent-orchestration/chat/provider-session.md).

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| A1 | Bật lại ghi checkpoint | | Mỗi lượt hoàn tất có checkpoint với Claude, Codex, Pi, OpenCode. Lượt lỗi, bị dừng, của subagent thì không |
| A2 | Một hàm tìm phiên, gồm cả phục hồi, hâm nóng và tiến trình ấm | | Hành vi không đổi, test hiện có vẫn đạt, không còn đường nào lấy phiên ngoài hàm này |
| A3 | `history.generation`, ràng buộc phiên, `seen` không vượt phần còn nợ | A2 | Phiên của thế hệ khác không được dùng, từ bất kỳ nguồn nào, cả sau khi khởi động lại |
| A4 | `fork_session` cho bốn provider, dùng ở lượt đầu của Side chat và Branch | A1, A3 | Prompt không có transcript, phiên nguồn không đổi. Khởi động lại engine vẫn nối đúng phiên vừa tách. Tách lỗi, thiếu checkpoint, khác provider hoặc thư mục thì dùng transcript và tin chỉ gửi một lần |
| A5 | Biên nhận gửi | | Tin nhận rồi mà chưa giao cho agent được chạy lại đúng một lần. Đã giao thì theo `recover_stale`. Không chạy song song cả hai |

Side chat và Branch thử `fork_session` ở chỗ không xóa gì, rồi chặng B mới dựa vào nó.

## B. Sửa tin nhắn

Thiết kế: [design.md](design.md). Hành vi: [product.md](product.md).

| # | Việc | Cần trước | Xong khi |
|---|---|---|---|
| B1 | `basedOn` ghi lúc soạn, một hàm quyết định cho tin và lệnh muộn, `review` trong hàng đợi | A3 | Bản sao offline có `Run`, `Steer`, `Interrupt`, tin hàng đợi, tin đang giữ dựa trên phần đã cắt: không cái nào tự chạy, không mất nội dung, lệnh dừng muộn bị bỏ qua |
| B2 | Bỏ kết quả của việc mà lượt giao đã bị cắt | A3 | Không đánh thức chat, dù việc đang chạy, xong chưa báo, đang trên đường hay đã báo. Child chat vẫn đọc được |
| B3 | Hàm cắt trong một commit và RPC `EditMessage` | A3, A5 | Xem danh sách dưới |
| B4 | Desktop: bút chì, trạng thái sửa, "Dừng và sửa", tin chờ xem lại | B1, B3 | Esc trả lại bản đang soạn và không gọi RPC nào. Máy cũ hoặc offline thì khóa kèm lý do. Đạt ở cả ba giao diện |
| B5 | Bộ đệm khi danh sách tin ngắn lại | B3 | Máy thứ hai đang mở chat, hoặc offline rồi quay lại, thấy đúng danh sách mới |
| B6 | Quảng cáo `message-edit-v1`, cập nhật `docs/`, ảnh chụp | tất cả | Chữ có trong `en.json` và `zh-Hans.json` |

**B3 xong khi:**

- Agent không biết nội dung đã xóa, dù phiên cũ còn ở bộ nhớ, dòng chat, journal hay do client gửi lên, và cả khi tiến trình ấm khởi chạy từ thế hệ cũ.
- Sửa tin đầu tiên: phiên mới, không có ngữ cảnh.
- Tắt engine sau từng bước 4 đến 7, giữa lúc nhận lệnh và ghi biên nhận, giữa biên nhận và sự kiện đầu tiên: không mất tin thay thế.
- "Dừng và sửa" dừng cả child chat. Dừng không được thì không cắt. Lượt dừng để lại câu trả lời dở thì sửa vẫn thành công.
- Còn tin trong hàng đợi: từ chối, hàng đợi giữ nguyên.
- Gửi lại cùng yêu cầu khi lượt thay thế đang chạy: không cắt thêm, không dừng lượt đó.
- Hai máy sửa cùng lúc: một bên thành công, bên kia nhận `changed` và giữ nội dung.
- Tin đầu sau khi sửa là lệnh gạch chéo: tin thường kế tiếp vẫn nhận đủ lịch sử, kể cả chat có phần `Fork` và đã đổi provider.
- File trong thư mục không đổi.

## C. Teleport dùng lại

Teleport hỏi cùng hàm tìm phiên (Native resume) và cùng bộ dựng transcript (Context handoff). Phần chuyển quyền chạy thuộc [teleport.md](../agent-orchestration/teleport.md).

## Kiểm tra tay, với provider thật

- Bảo agent nhớ một từ, sửa thành từ khác, hỏi lại. Lặp lại với cả bốn provider và sau khi khởi động lại app.
- Sửa khi child chat đang chạy, và sau khi nó đã báo kết quả.
- Hai máy: sửa ở máy này, xem ở máy kia. Một máy mất mạng, gửi tin, rồi có mạng lại.
- Tắt hẳn engine ngay sau khi bấm gửi.

## Khi review, hỏi ba câu

1. Còn đường nào lấy phiên mà không qua hàm chung không?
2. Có thời điểm tắt máy nào làm mất tin mới không?
3. Có tin nào của người dùng bị bỏ âm thầm không?

## Rủi ro

| Rủi ro | Cách xử lý |
|---|---|
| Sót một đường tìm phiên, agent "nhớ" phần đã xóa | A2 gom trước mà không đổi hành vi. Test từng nguồn cũ |
| Biên nhận nằm trên đường của mọi tin | Một tệp nhỏ trước mỗi lần giao. Đo độ trễ |
| Ba giao diện chép code của nhau, sửa sót một nơi | Test chạy trên cả ba |

## Test

Mỗi lần chỉ chạy một build hoặc test, qua `~/.cache/zeron-build/one.sh`. Các suite liên quan: `zeron-engine` (`side_chats`, `delegation`, `provider_switch`, `restart_resume`, `message_queue`, `cloud_side_chats`, `delete_ends_run`, `turn_checkpoints`), `zeron-harness`, `zeron-doc`, `zeron-client`, `zeron-mcp`, và `scripts/ci/test-zgx.sh` với `rust`, `tests`, `ui`.
