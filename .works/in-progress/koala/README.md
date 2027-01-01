# Koala · Đăng nhập, kết nối và đồng bộ

[Roadmap Koala](roadmap.md) · [Roadmap chung](../roadmap.md)

Bản thiết kế triển khai · 01/01/2027 · Đối chiếu working tree Zeron tại HEAD `4d9625b04` có thay đổi chưa commit. **Chưa triển khai**. Tên API, kiểu dữ liệu, giới hạn và ví dụ cấu hình dưới đây là đề xuất để viết code và test. Khi các ghi chú nghiên cứu cũ khác tài liệu này, dùng quyết định trong thư mục này cho Koala v1.

**Đích đến.** Trên Mac, người dùng mở project và chạy một agent. Điện thoại đã ghép có thể xem chữ xuất hiện, gửi prompt và tiếp tục xem khi đổi mạng. Với project bật Cloud Sync, một máy vừa đăng nhập sẽ đọc được những gì VPS đã lưu ngay cả khi Mac ngủ. Với project chỉ ghép riêng, chặn hoàn toàn Koala Cloud vẫn dùng được. Khi Mac ngủ, không máy nào tự ý chạy lại agent thay Mac.

## Đọc theo nhu cầu

| Bạn cần quyết định gì? | Đọc trước | Khi bắt đầu code |
|---|---|---|
| Bản đầu giải quyết gì, chấp nhận đánh đổi nào? | [Kiến trúc và quyết định](architecture.md) | [Các tình huống xuyên suốt](flows.md) |
| Sửa đâu trong repo, phần nào giữ lại? | [Cây dự án và phụ thuộc](structure.md) | [Bản đồ chuyển đổi](migration.md) |
| Login, kết nối máy không có trình duyệt, thu hồi quyền? | [Tài khoản và thiết bị](spec/auth.md) | [Hợp đồng mạng](spec/wire.md) |
| Tránh mở 80 socket, chuyển Wi-Fi sang 5G? | [Kết nối và điều tiết](spec/transport.md) | [Đo hiệu năng](verification.md) |
| Mất ACK, crash, sửa message, replay và chống chạy lại? | [Đồng bộ bền vững](spec/sync.md) | [Ví dụ trình tự và lỗi](flows.md) |
| Viết backend và vận hành VPS? | [Dữ liệu và API Cloud](spec/cloud.md) | [Deploy, backup, sự cố](operations.md) |
| Bắt tay triển khai từ PR nào? | [Kế hoạch tăng dần](plan.md) | [Ma trận nghiệm thu](verification.md) |

**Đọc nhanh** phần còn lại của trang này. **Đọc thiết kế** theo thứ tự kiến trúc → flow → cấu trúc. **Nhận một việc** bằng cách tìm mã PR trong plan, mở đúng spec và chạy các ca kiểm chứng được dẫn chiếu. Mỗi spec giữ một loại hợp đồng để thay đổi TTL, frame hoặc cursor ở một nơi.

## Chốt phạm vi

| Chế độ theo project | Thiết lập | Nội dung rời host | Khi mất VPS |
|---|---|---|---|
| Local | Mặc định với dữ liệu cũ và khi chưa chọn đồng bộ | Không có đồng bộ Koala | Engine và giao diện local hoạt động |
| Private | Chủ host ghép thiết bị, chọn project và quyền | Chỉ tới peer được duyệt qua LAN, Tailscale hoặc SSH | Tiếp tục nếu đường riêng còn hoạt động |
| Cloud Sync | Login Google/GitHub và tạo project Cloud hoặc bật sync rõ ràng | Bản lịch sử đã lọc lên VPS. Live có thể qua direct hoặc relay | Host vẫn chạy local, outbox giữ thay đổi. Quyền điều khiển Cloud bị chặn khi mất kênh kiểm soát |

Đây là chính sách truyền dữ liệu của Koala. Provider AI, Tailscale hay SSH do người dùng chọn vẫn có yêu cầu mạng riêng. Đăng nhập chỉ tự tải project Cloud. Không tự đăng ký mọi repo hay nhập lịch sử cũ. Không có org, member, team, personal org ẩn hoặc bước chọn workspace. Mỗi tài khoản là một miền dữ liệu độc lập.

## Ba mốc bàn giao

1. **Personal dùng được**. Một host, một viewer, ghép riêng, xem tail, stream, gửi prompt và reconnect khi Cloud bị chặn. Thử desktop và mobile thật.
2. **Cloud dùng được**. VPS nhận login trực tiếp, đồng bộ nhiều thiết bị cùng tài khoản, relay khi không có đường riêng, máy mới xem được bản sao lúc host ngủ.
3. **Đủ điều kiện beta**. Kiểm chứng phân quyền, giới hạn tài nguyên, migration có rollback, phục hồi sau crash, backup đã restore thử và số đo có thể tái hiện.

Chưa đưa vào v1 việc tự chuyển host, nhận lệnh thực thi khi host offline, đồng bộ toàn repo, E2EE lịch sử, triển khai agent công cộng trên VPS, WebRTC xuyên NAT mới hoặc thanh toán. Đưa từng mục trở lại bằng một quyết định riêng sau khi có số liệu.

## Điểm bắt đầu cho người nhận việc

Mở [PR 00–03](plan.md) trước khi đổi transport. Chụp baseline trên dữ liệu giả, khóa hành vi chọn profile và test đổi tài khoản. Chưa cần VPS để làm các PR này. Không chạy installer, xóa profile, migrate dữ liệu thật hoặc thay địa chỉ Edge của bản đang dùng để thử nghiệm.
