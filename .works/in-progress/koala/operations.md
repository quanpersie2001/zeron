# Runbook dự kiến cho VPS

[Trang đầu](README.md) · [Backend](spec/cloud.md) · [Nghiệm thu](verification.md)

Runbook dùng để xây infra/vps ở PR 10. Repo chưa có dịch vụ koala-cloud theo thiết kế này. Các bước dưới đây mô tả trạng thái đích, không phải lệnh triển khai có thể chạy ngay trên Zeron.

## Topology và bí mật

| Thành phần | Kết nối | Dữ liệu bền |
|---|---|---|
| Caddy | Public HTTPS/WSS 443, reverse proxy nội bộ. Chọn cách cấp chứng chỉ phù hợp nếu không dùng cổng 80 | Cert và state tách riêng |
| koala-cloud | Chỉ nhận từ proxy trong mạng Compose, outbound tới IdP và dịch vụ được bật | Volume file riêng, khóa ký ngoài image |
| PostgreSQL | Chỉ nhận trong mạng private, role migrator khác runtime | Volume DB và backup ngoài VPS |
| koala-engine cá nhân nếu có | Outbound như một thiết bị. SSH tùy chọn theo chính sách chủ máy | User hệ điều hành và home riêng, không đọc môi trường Cloud |

Chỉ tin forwarded headers từ proxy đã cấu hình. Chặn log Authorization, Cookie, query callback, QR, body chat và URL đính kèm có quyền truy cập. Tách lối quản trị hệ thống khỏi cổng ứng dụng. Không public DB hay endpoint metrics.

## Mẫu hợp đồng cấu hình

| Nhóm | Tên đề xuất | Kiểm tra khi khởi động |
|---|---|---|
| Public | KOALA_PUBLIC_ORIGIN, KOALA_SERVER_ID | HTTPS đúng domain và server ID ổn định. Không dựng callback từ Host header |
| Database | DATABASE_URL_FILE, MIGRATOR_URL_FILE | Secret riêng, runtime không được đọc file của migrator |
| OAuth | GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET_FILE, GITHUB_CLIENT_ID, GITHUB_CLIENT_SECRET_FILE | Callback HTTPS đã đăng ký chính xác. Provider thiếu config bị ẩn và báo lỗi cấu hình trong staging |
| Phiên | SIGNING_KEY_FILE, SIGNING_KEY_ID, PREVIOUS_PUBLIC_KEYS_FILE | Có key hiện hành, hỗ trợ luân chuyển và chấp nhận key cũ trong thời gian chuyển |
| File | BLOB_ROOT, MAX_ATTACHMENT_BYTES, USER_STORAGE_QUOTA_BYTES | Có quyền ghi ở volume đúng, quota không âm, disk watermark |
| Mạng | MAX_WS_PER_USER, MAX_QUEUE_BYTES, RELAY_BYTES_PER_USER | Có giới hạn hữu hạn và số liệu saturation |
| Phát hành | ENABLE_CLOUD_ENROLLMENT, ENABLE_UPLOAD, ENABLE_RELAY | Tắt từng tính năng mà vẫn cho logout, revoke và đọc lịch sử hợp lệ |

Chỉ commit .env.example chứa placeholder. Tách production và staging theo domain, OAuth client, DB, signing key và volume. Không mang credential production vào fixture.

## Lần dựng đầu

1. Chốt region theo RTT người dùng và host. Đo upload và download, không chỉ ping. Tạo DNS, TLS, callback OAuth, Universal Links và App Links. Kiểm chứng file liên kết với bundle ID và định danh ký app thật.
2. Build image từ commit đã ghi nhận. Quét dependency, kiểm tra image không chứa profile hoặc secret. Pin version PostgreSQL và image digest, chọn volume ngoài vòng đời container.
3. Tạo DB và role, chạy migrator đúng một lần dưới lock. Kiểm schema version, RLS và policy bằng runtime role. Thử truy vấn chéo hai tài khoản staging trước khi bật enrollment.
4. Khởi động API với upload và relay tắt. Liveness chỉ báo process đang đáp ứng. Readiness thử DB, schema tương thích, key cần thiết và khả năng phục vụ storage. Health public không trả đường dẫn máy hay cấu hình secret.
5. Chạy smoke Google, GitHub, liên kết tài khoản, login hai máy, đóng WSS rồi resume. Bật sync trên một project giả. Tắt host, mở lịch sử từ thiết bị chưa có cache. Sau đó bật relay, đo thời gian đến paint, kiểm tắt Cloud không phá private.
6. Tạo backup, restore trong mạng tách biệt, so cursor và file. Chỉ khi đạt B05 mới dùng dữ liệu thật.

## Update và rollback

Dùng expand → deploy → backfill → contract. Phiên bản mới đọc được cột cũ. Migration đầu chỉ thêm cấu trúc tương thích. Trước deploy ghi head, tuổi outbox, tỷ lệ lỗi và version client. Dừng nhận kết nối mới, gửi goaway, chờ ACK đang commit trong deadline, đóng socket còn lại. Một VPS sẽ có khoảng gián đoạn, client phải resume được.

Nếu bản mới lỗi thì tắt tính năng mới và quay image đã biết tốt khi schema còn tương thích. Nếu không, dừng ghi, snapshot cả DB và file trước khi quyết định khôi phục. Không tự chạy down migration phá dữ liệu. Chỉ bỏ cột hoặc protocol cũ khi đã qua cửa sổ rollback và không còn client được hỗ trợ cần chúng.

## Backup và khôi phục

Chốt RPO và RTO thật trước beta. Mục tiêu thử ban đầu là mất tối đa 24 giờ dữ liệu Cloud sau sự cố mất toàn VPS và phục hồi trong 4 giờ. Nếu không chấp nhận khoảng mất này, thêm lưu WAL ngoài máy và tăng tần suất snapshot file. ACK ứng dụng xác nhận commit ở VPS, không chứng minh bản sao off-site đã cập nhật.

- Backup DB nhất quán cùng manifest các blob bất biến. Tạm dừng garbage collection trong lúc xuất, kiểm checksum từng file được tham chiếu rồi mới hoàn tất manifest. Lưu off-site có mã hóa, hạn giữ rõ ràng và kiểm tra độc lập việc đọc khóa. Quản lý key ký session tách khỏi backup dữ liệu.
- Restore vào môi trường cô lập, chặn push, OAuth thật và outbound đến host. Kiểm migration version, count, RLS, file thiếu, tombstone và mốc từng chat. Thử mở chat dài, download file theo đúng quyền và từ chối tài khoản khác.
- Khi phục hồi production từ bản cũ, khóa sync, tăng recovery_generation ngoài bản backup bị lùi. Vô hiệu session cũ, không hồi sinh grant bị revoke, yêu cầu duyệt lại nếu không có log an toàn. Đối chiếu sổ xóa và tắt sync trước khi mở truy cập. Nếu chưa chứng minh được, giữ tài nguyên quarantined.
- Nếu S thấp hơn A, host giữ nguyên DB gốc, gửi bản projection mới vào binding phục hồi đã được xác nhận. Không tự lấy dữ liệu từ viewer làm nguồn chuẩn. Host offline thì báo rõ mốc phục hồi và chờ host. Kiểm receipt, checkpoint và file rồi mới phát catalog mới.
- Ghi thời gian bắt đầu, mốc backup gần nhất có thể dùng, dữ liệu mất thực tế và thời gian mở lại. Lặp restore sau thay schema lớn và định kỳ trước mỗi đợt mở rộng.

## Sổ xử lý sự cố

| Tín hiệu | Hành động ban đầu | Kiểm tra trước khi mở lại |
|---|---|---|
| Dial hoặc reconnect đồng loạt | Phân nhóm theo mạng, phiên bản, deploy và thời điểm token hết hạn. Kiểm jitter, TLS và health | Không có timer reconnect theo từng chat, queue giảm |
| p95 draft tăng nhưng RTT ổn | Tách thời gian render, journal, khóa mở doc và byte replay. Giảm tốc replay nền | So trace trước/sau trên cùng fixture |
| DB chậm hoặc mất kết nối | Dừng ACK và ghi mới, không đưa vào queue vô hạn. Giữ outbox host | Kiểm sequence, transaction lỗi và duplicate khi client retry |
| Disk gần đầy | Dừng nhận attachment mới, báo quota. Không xóa journal hay backup duy nhất | Đủ free space, dọn staging qua manifest, thử upload/download |
| Revoke không tới host | Ngắt control và phiên bị ảnh hưởng, buộc refresh grants trước khi cho điều khiển | Thử command bị từ chối trên cả relay và direct |
| Nghi lộ dữ liệu | Dừng đường xuất liên quan, bảo toàn log đã lọc, xác định user và dữ liệu chịu ảnh hưởng | Sửa filter và phân quyền, xử lý bản sao cũ, xác minh lại và thông báo theo quy trình sự cố |

## Đo sức chứa

Đếm kết nối theo profile, không suy từ tổng chat. Báo cáo RAM theo số socket nhàn rỗi, kết nối active, high-water hàng đợi và bytes ráp frame. Tách egress của relay, history, file, backup. Ví dụ 10 viewer × 10 KiB/s × 8 giờ/ngày × 30 ngày tương đương khoảng 82,4 GiB mỗi tháng cho một chiều relay. Đây là phép tính tải giả định. Lập dashboard gồm p50/p95/p99, queue age, ACK lag, disk, DB lock, OAuth error rate, file staging, backup age và lần restore thành công cuối. Không dùng email hay nội dung chat làm label.
