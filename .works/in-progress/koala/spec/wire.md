# Hợp đồng truyền mạng v1

[Trang đầu](../README.md) · [Transport](transport.md) · [Sync](sync.md) · [API VPS](cloud.md)

## Điều kiện tương thích

MVP dùng frame JSON UTF-8 trên WSS để dễ tạo fixture đa nền tảng. ID là chuỗi opaque. Số thứ tự bền là chuỗi thập phân không dấu, parse sang u64 có kiểm tra biên và so sánh số, tránh mất chính xác qua Luau hoặc JavaScript. Các offset byte trong frame nhỏ là số nguyên có giới hạn. Thời gian máy chỉ để hiển thị và đo. Không phân thứ tự bằng timestamp. Nội dung file đi qua API riêng.

Client gửi hello với major versions hỗ trợ, capability, kích thước nhận tối đa và connection nonce sau khi transport xác thực. Server trả welcome với version giao nhau, connection_id mới, heartbeat và limits. Unknown major → upgrade_required. Capability thiếu thì bỏ tính năng tùy chọn, ví dụ không gửi overlay khi client chỉ đọc bản bền. Từ chối payload command sai schema hoặc trường điều khiển lạ. Trường hiển thị bổ sung phải có mặc định an toàn. Gặp loại row bền không hiểu thì dừng tăng cursor, yêu cầu snapshot tương thích hoặc nâng cấp.

## Khóa định danh

| Trường | Phạm vi | Ý nghĩa khi retry |
|---|---|---|
| connection_id, stream_id | Một phiên transport | Đổi khi reconnect, không dùng để dedup nghiệp vụ |
| request_id | Một lần gọi | Mới cho mỗi attempt, phản hồi cùng ID |
| command_id | Một ý định trong chat của một principal ổn định | Giữ nguyên xuyên retry và đổi route trong cùng grant |
| turn_id, message_id | Host cấp, ổn định suốt lượt hoặc message | Gắn draft, trạng thái và bản bền |
| host_epoch | Đời chủ chat, bằng 1 trong v1 | Khác epoch thì không nối seq hoặc retry command |
| sync_id | Binding Cloud đang được phép xuất | Cấp mới khi bật lại sau disable. Batch cũ bị từ chối |
| batch_id | Một lô đã đóng băng trong outbox | Retry giữ nguyên ID và bytes |
| seq, account_seq | Riêng theo chat hoặc danh mục user | Cursor là mốc liên tục đã commit, không phải max đã nhận |

Ví dụ dùng ID rút gọn. user_id lấy từ principal xác thực, không lấy từ JSON do client khai. Server gắn host và user cho luồng đã kiểm quyền. Direct private có namespace của peer đã ghép, không cần user_id Cloud.

### Control và đăng ký

```json
{"v":1,"type":"subscribe","stream_id":"s7","request_id":"r2","body":{"kind":"chat","project_id":"a","chat_id":"c","host_epoch":"1","after_seq":"42","tail_limit":100}}
```

Mỗi subscription có một chủ và generation. Subscribed trả high_water, seq_floor và nguồn. Sau replay trả caught_up tại high_water đã chụp. Có thể còn live frame tới sau. Unsubscribe giải phóng queue, permit và observer liên quan. Sau reconnect gửi lại intent subscribe, không reuse stream_id cũ.

### Gửi lệnh và đọc trạng thái

```json
{"v":1,"type":"command.submit","stream_id":"s7","request_id":"r3","body":{"chat_id":"c","host_epoch":"1","command_id":"k9","kind":"run","text":"Đọc README","attachment_ids":[]}}
```

```json
{"v":1,"type":"command.status","stream_id":"s7","request_id":"r3","body":{"command_id":"k9","state":"accepted_host","turn_id":"t2"}}
```

Client tra cứu bằng command.lookup với cùng key. Phản hồi accepted_host chỉ phát sau khi host sở hữu lệnh bền. Lỗi HTTP, timeout, relay receipt và socket close không phải bằng chứng lệnh chưa chạy. Không retry qua grant private khác nếu vừa mất quyền Cloud.

### Draft và bản xác nhận

```json
{"v":1,"type":"draft.append","stream_id":"s7","body":{"turn_id":"t2","message_id":"m4","base_revision":"7","draft_revision":"8","offset_bytes":5,"text":" bạn"}}
```

```json
{"v":1,"type":"chat.batch","stream_id":"s7","body":{"chat_id":"c","host_epoch":"1","sync_id":"b1","batch_id":"x5","first_seq":"43","rows":[{"seq":"43","kind":"message.upsert","message_id":"m4","revision":"8","turn_id":"t2","role":"assistant","text":"Chào bạn","draft_through":"8","status":"streaming"}]}}
```

```json
{"v":1,"type":"chat.ack","stream_id":"s7","body":{"chat_id":"c","host_epoch":"1","sync_id":"b1","batch_id":"x5","through_seq":"43","duplicate":false}}
```

ACK trên kết nối upload do VPS phát sau commit. ACK viewer chỉ nói viewer ghi cache xong, không cho phép xóa outbox host. Credit do transport trả khi giải phóng buffer, không xác nhận dữ liệu bền. Chat private dùng binding cục bộ riêng và không gửi batch cho Cloud.

## Từ điển frame tối thiểu

| Nhóm | Frame | Quy tắc |
|---|---|---|
| Phiên | hello, welcome, auth.renew, ping, pong, goaway | Ưu tiên cao, không ghi nội dung auth vào trace |
| Quyền | grant.changed, device.revoked | Tạm khóa quyền bị ảnh hưởng, làm mới trước khi dispatch |
| Điều tiết | subscribe, subscribed, unsubscribe, credit, reset | Một stream nghẽn không chiếm hết byte của connection |
| Danh mục | account.page, account.change, account.caught_up | Summary, read cursor, archive và tombstone |
| Chat | chat.batch, chat.ack, chat.caught_up, snapshot.required | message.upsert, message.delete, turn.state, history.invalidate và tombstone |
| Overlay | draft.append, draft.snapshot, draft.clear | Không ghi journal mỗi token. Khi mất đoạn yêu cầu snapshot |
| Lệnh | command.submit, command.lookup, command.status | Kiểm tra quyền khi nhận và trước khi chạy |
| Tương tác | approval.respond, terminal.attach, terminal.output, terminal.input | Approval phải đúng request đang mở. Input không retry sau reconnect |
| Lỗi | error với code, request_id, retry_after_ms tùy chọn | Không phát nội dung ngoại lệ provider hay đường dẫn máy |

## Hành vi theo lỗi

| Code | Hành vi phía nhận |
|---|---|
| unauthenticated | Một lần làm mới phiên hợp lệ, nếu thất bại yêu cầu login |
| forbidden, grant_revoked | Đóng stream bị ảnh hưởng, không thử route khác để né quyền |
| not_found | Không tiết lộ resource của user khác. Xác minh lại danh mục |
| seq_gap | Server trả expected_seq, gửi lại batch còn thiếu hoặc bắt đầu snapshot có kiểm tra |
| snapshot_required | Dừng apply luồng đó, tải baseline rồi replay |
| stale_binding, stale_epoch | Dừng upload, reconcile binding, không tự mở lại bằng ID cũ |
| command_conflict | Cùng ID nhưng payload khác, hiển thị lỗi local intent |
| host_offline, unknown | Tra cứu trạng thái trước khi cho phép retry |
| slow_consumer, rate_limited | Tôn trọng retry_after, giảm tải nền, resume theo cursor |
| frame_too_large | Dùng phân trang hoặc file riêng, không retry nguyên frame |
| upgrade_required | Cho đọc cache có nhãn stale, hướng dẫn nâng cấp, không tiến cursor |

Golden tests gồm encode/decode tất cả JSON trên giữa hai phiên bản client, ký tự nhiều byte, số seq lớn hơn 2^53, full snapshot sau compact, duplicate, gap, stale epoch và unknown command field.
