# Koala Cloud · Backend một VPS

[Trang đầu](../README.md) · [Phiên và grant](auth.md) · [Sync](sync.md) · [Vận hành](../operations.md)

## Phạm vi của process

Caddy kết thúc TLS và forward tới Axum trong mạng nội bộ. Một process koala-cloud mở HTTP API, WSS, connection registry và worker định kỳ cho cleanup. PostgreSQL giữ dữ liệu phải qua được restart. Volume file nằm ngoài web root. Presence, bảng route và tín hiệu đánh thức subscriber ở RAM, có thể tạo lại. Tắt process không được làm mất lệnh đã được host nhận hay lịch sử mà VPS đã ACK trong DB còn nguyên.

Process không giữ repo, không nạp harness, không có Docker socket. Host cá nhân luôn online là một cài đặt koala-engine riêng. Khi VPS chỉ làm relay, provider vẫn chạy trên host. Tương tác live với agent cần cả host đang kết nối và grant hợp lệ. Đọc lịch sử đã sync không cần host online.

## API đề xuất cho v1

Tất cả đường dẫn dưới đây có prefix `/v1`. Public chỉ gồm khởi tạo OAuth, callback, exchange, refresh có bằng chứng hợp lệ và health tối giản. API private bắt buộc principal đã xác thực. Các ID trong path là đầu vào cần kiểm quyền. Không chấp nhận user_id từ client làm căn cứ phân vùng.

| Method và path | Caller | Kết quả và điều kiện |
|---|---|---|
| POST /auth/start | App | Giao dịch ngắn hạn và URL trình duyệt, kiểm provider và callback |
| GET /auth/callback/{provider} | Browser | Xác minh state, redirect với mã dùng một lần |
| POST /auth/exchange, /auth/refresh | App | Phiên gắn thiết bị và refresh mới. Không trả token provider |
| POST /auth/logout | Session | Revoke session hiện tại, đóng WSS và dừng cấp ticket |
| GET /me, /devices | Session | Danh tính, thiết bị của chính tài khoản, seen_at có giới hạn tần suất ghi |
| POST /devices/{id}/revoke | Chủ tài khoản đã xác nhận lại | Thu hồi credential và vô hiệu grant liên quan |
| POST /hosts/{id}/requests | Viewer | Yêu cầu scope theo project, trả request ID chứ chưa cấp quyền |
| POST /hosts/{id}/grants | Host đích | Phê duyệt sau xác nhận local, trả grant version |
| POST /hosts/{id}/tickets | Viewer có grant | Ticket ngắn hạn cho đúng host và project khi dùng direct với quyền Cloud |
| DELETE /hosts/{id}/grants/{grant} | Chủ host | Gỡ grant idempotent, đẩy revoke qua kênh control |
| GET /ws | Thiết bị | Upgrade WSS. Kiểm auth trước dispatch. Hello và resume theo [wire](wire.md) |
| GET /catalog | Viewer | Snapshot phân trang hoặc replay theo account_seq |
| POST /projects/{id}/bindings | Host | Tạo binding có sync_id và host đã xác minh. Retry bằng idempotency key |
| POST /projects/{id}/disable | Chủ sở hữu | Dừng nhận upload cũ, trả version mới |
| DELETE /projects/{id}/replica | Chủ sở hữu xác nhận lại | Tombstone, ngừng download, bắt đầu cleanup. Tách khỏi xóa local |
| GET /chats/{id}/tail | Viewer | Tail, cursor, token phân trang và thời gian sync cuối |
| GET /chats/{id}/messages | Viewer | Trang cũ theo token, không trả trang từ generation khác |
| POST /attachments, PUT /attachments/{id}/content | Host hoặc viewer được phép | Khởi tạo metadata và ghi file staging, có giới hạn byte |
| POST /attachments/{id}/complete | Uploader | Xác minh kích thước và checksum, trả ID ready |
| GET /attachments/{id}/content | Chủ tài khoản được phép | Kiểm lại binding, trạng thái ready và quyền tham chiếu trước khi stream |

Batch chat đi qua WSS và chỉ có một hàm apply trong backend. Không xây thêm đường ghi HTTP xử lý luật khác. Đường tail HTTP hỗ trợ mở lạnh và fallback khi replay vượt budget. Với cặp riêng, gateway host cung cấp dữ liệu tương đương trong phiên private, tắt các endpoint quản trị Cloud.

## Schema logic và migration

ID có thể dùng UUID, seq là BIGINT dương trong giới hạn PostgreSQL. Cấm cấp vượt miền số chung. Mốc thời gian lưu UTC. Các cột dưới đây nêu ràng buộc cần thiết, chưa phải SQL chạy production. Mỗi bảng con có user_id và khóa ngoại ghép về cha thuộc cùng user. ID nội bộ do server cấp, ID local cần mapping ổn định khi import.

| Migration | Bảng và khóa | Hành vi |
|---|---|---|
| 01 | users(id), identities(provider, subject) unique, user_id | Một user nhiều identity, không lấy email làm khóa |
| 01 | auth_transactions(id, provider, intent, state_hash, challenge, key_ref, expires_at, consumed_at) | Dọn giao dịch lỗi thời. Ghi nonce và verifier theo cơ chế bảo vệ secret của backend |
| 02 | devices(user_id,id), public_key, platform, revoked_at | Chủ sở hữu bất biến. Xem lại thiết bị khi key thay đổi |
| 02 | sessions(user_id,id), device_id, family_id, expires_at, revoked_at và refresh_tokens(session_id, hash, used_at) | Chống replay, khóa khi rotate. Giữ bằng chứng token đã dùng tới khi family hết hạn |
| 03 | projects(user_id,id), metadata_version, display_name, disabled_at | Update có expected_version. Không chứa path host |
| 03 | host_grants(user_id,id), host_id, viewer_id, project_id, scopes, version, revoked_at | FK tới hai thiết bị và project cùng user. Không cấp xuyên user |
| 04 | chats(user_id,id), project_id, host_id, host_epoch, sync_id, head_seq, seq_floor, checkpoint_seq, deleted_at | Một host hợp lệ. Lock row này trước khi đổi head hoặc vô hiệu binding |
| 04 | messages(user_id,chat_id,message_id), revision, order_key, dto, deleted_at | Index theo user, chat, order_key và message_id. Bản phục vụ tail |
| 04 | chat_rows(user_id,chat_id,sync_id,seq), batch_id, payload | PK theo binding và seq. Chỉ giữ cửa sổ replay |
| 04 | batch_receipts(user_id,chat_id,sync_id,batch_id), digest, first_seq, last_seq | Unique batch. Phát hiện cùng ID khác bytes và trả ACK lặp |
| 04 | snapshots(user_id,chat_id,sync_id,through_seq), schema_version, object_ref, checksum | Chỉ compact sau khi snapshot đã kiểm tra có thể đọc |
| 05 | account_heads(user_id,head_seq), account_events(user_id,account_seq), kind, resource_id, version | Tăng theo transaction. Summary đổi mới phát sự kiện, không ghi cho từng token |
| 05 | attachments(user_id,id), project_id, object_key, length, checksum, state, expires_at | Object key ngẫu nhiên, unique. Cleanup staging và blob mất tham chiếu |
| 05 | audit_log(user_id,id), actor_device, action, result, at | Chỉ metadata cần điều tra, chính sách lưu hữu hạn |

ID đời host cố định trong v1. Khi đăng ký lại sau disable, tạo sync_id mới, cấp baseline riêng và ngắt mọi subscription cũ. Ràng buộc của messages bên trên giả định một replica hiện hành mỗi chat. Không cho phép worker của đời trước ghi vào replica vừa thay.

### Đăng ký ban đầu và race với hủy đồng bộ

Host gửi project_id, danh sách chat được chọn và idempotency key. Backend đối chiếu device và quyền sở hữu rồi trả sync_id cùng trạng thái initializing. Mỗi chat có head riêng, có thể dùng chung sync_id của lần bật project đó. Với chat mới, host gửi baseline ở một mốc bền g. Nếu cần nhiều trang, ghi vào staging theo upload_id và số trang, phục hồi từ trang thiếu. Sau khi xác minh manifest, commit baseline và cursor bắt đầu cùng transaction. Quy ước baseline đầu tiên ở seq 0. Phân biệt bằng trạng thái ready, vì chat đang initializing cũng có head bằng 0.

Chỉ bắt đầu cấp seq 1 cho phần thay đổi sau g khi đã lưu projection index cho baseline. Trong lúc xuất, G tiếp tục tăng, nên không cần chặn agent. Khi mất ACK finalize, host tra trạng thái bằng upload_id trước khi retry. Client mới không bao giờ nhận nửa baseline. Nếu disable cạnh tranh với finalize, cả hai phải khóa cùng binding và kiểm tra trạng thái tại commit. Disable thắng thì upload bị loại. Finalize thắng thì disable ngay sau đó chặn các batch tiếp theo và giữ bản vừa lưu cho tới lệnh xóa.

### Quyền truy cập và connection pool

Backend lấy user từ phiên đã xác minh, mở transaction và thiết lập scope bằng SET LOCAL qua tham số an toàn. Thiết lập [PostgreSQL RLS](https://www.postgresql.org/docs/current/ddl-rowsecurity.html) với USING và WITH CHECK, runtime role không phải owner bảng, không có BYPASSRLS. Tách quyền migration khỏi runtime. Auth chưa có user dùng đường truy vấn tối thiểu cho login, không cho đọc transcript. Transaction kết thúc phải xóa scope của connection pool. Test pool một connection chạy xen kẽ U và U2, cả lỗi và rollback. Không dựa riêng vào RLS cho cache, fan-out hoặc file.

## Nhận batch từ host

1. Kiểm cấu trúc và byte trước khi mở transaction. Bắt buộc đúng schema, seq liên tục, IDs thuộc chat, payload không chứa trường nội bộ. Không cho viewer gửi chat.batch để giả host.
2. Lock binding, kiểm host, epoch, sync_id, trạng thái active và user. Tra receipt trong transaction. Receipt khớp digest thì trả ACK lặp. Cùng ID khác bytes trả conflict. Nếu receipt đã dọn và last_seq ≤ head thì không apply lại, trả trạng thái yêu cầu reconcile watermark. Batch cắt ngang head bị từ chối.
3. Nếu first_seq khác head+1, trả expected_seq. Nếu đúng, apply row theo revision, lưu chat_rows, receipt và tăng head. Ghi summary hoặc tombstone cùng account_event nếu cần. Mọi transaction tác động nhiều khóa dùng thứ tự khóa cố định. Không chờ socket hay upload blob trong transaction.
4. Commit thành công rồi mới ACK và đánh thức subscriber. Nếu chết sau commit trước khi fan-out, client dò head sau reconnect hoặc heartbeat. Khi DB lỗi, trả lỗi tạm thời hoặc ngắt, không phát ACK sớm.
5. Worker compact chụp snapshot nhất quán ở mốc K, ghi tệp tạm, xác minh checksum và đọc lại, sau đó commit metadata. Chỉ dọn row ≤ K đã phủ, cập nhật seq_floor nguyên tử và giữ receipt phù hợp thời gian retry. Dọn tệp mồ côi bằng job kiểm tra tham chiếu. Khôi phục khi compact đang chạy là một test bắt buộc.

## File, quota và tài nguyên

Trước upload, đặt chỗ theo user, quota và bytes khai báo trong transaction ngắn. Giới hạn cả byte thực nhận và số request đang mở. Không dùng filename làm đường dẫn. Ghi staging bằng ID server cấp. Khi complete, kiểm checksum, đổi sang ready sau khi file bền. Nếu tiến trình chết giữa rename và DB commit, worker xử lý theo trạng thái staging và không cấp download trước ready. ID file chỉ hợp lệ trong cùng tài khoản và project. File private truyền trực tiếp qua cặp đã cấp quyền.

Khi file vượt quota, cho phép bỏ attachment rồi gửi lại, không âm thầm đẩy lên dịch vụ khác. Nếu người dùng thay nội dung sau lỗi, tạo command_id mới. Với storage đầy, tạm dừng nhận upload mới, ưu tiên đọc và thu hồi quyền. Giữ outbox ở host, hiển thị lỗi và hỗ trợ retry sau khi đủ chỗ. Đặt ngưỡng giới hạn riêng cho byte relay, đăng nhập, ghép máy, số subscription, upload và số session mỗi tài khoản.

## Những thứ chưa cần trên VPS

Không có Redis, hàng đợi Kafka, container chạy provider cho khách, TURN riêng hay dịch vụ quản trị nhiều tenant. Trước khi thêm node thứ hai, đo outbound traffic, số socket, thời gian chờ DB và peak memory. Khi cần scale, tách mapping device → gateway và kênh báo thay đổi giữa node. Vẫn đọc replay từ DB sau missed notification.
