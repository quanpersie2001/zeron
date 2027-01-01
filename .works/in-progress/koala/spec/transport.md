# Transport · Kết nối, multiplex và chuyển đường

[Trang đầu](../README.md) · [Mẫu frame](wire.md) · [Luồng đổi mạng](../flows.md) · [Thử tải](../verification.md)

## Đơn vị lập lịch

Một tiến trình sở hữu một pool theo profile. Desktop dùng engine để chia sẻ kết nối cho nhiều cửa sổ. Mobile dùng một client Rust cho phiên đang hoạt động. Trong mỗi profile Cloud, đích mặc định là một WSS outbound được xác thực cho thiết bị. Mở thêm phiên direct chỉ khi có nhu cầu giữa hai máy. Các cửa sổ subscribe cùng chat dùng một observer chung với refcount. Không ánh xạ số document cached sang số socket, timer reconnect hoặc queue.

Vòng đời observer và vòng đời kết nối khác nhau. Khi mở sidebar 80 chat, tạo một subscription danh mục. Khi mở C ở hai cửa sổ, chỉ có một subscription live cho C. Đóng một cửa sổ thì giảm refcount. Đóng cả hai thì hủy live sau khoảng giữ ấm ngắn, vẫn phát summary qua danh mục và giữ công việc outbox đến khi ACK. Writer đang chạy không ép mở socket riêng cho chat của nó.

## Chọn route

| Nguồn | Route ban đầu | Nâng cấp | Nếu không tới được |
|---|---|---|---|
| Cùng host | IPC có xác thực | Không | Hiện trạng thái daemon, không tự đăng nhập |
| Private LAN | WSS với host key đã ghép | Thử địa chỉ LAN đã xác minh khi đổi subnet | Offline, vẫn xem cache |
| Private Tailscale | Địa chỉ tailnet hoặc MagicDNS | Kết nối lại cùng danh tính host | Báo tailnet không tới được |
| Private SSH desktop | SSH forward tới gateway loopback | Reconnect có kiểm tra host key | Yêu cầu xác thực lại khi cần |
| Cloud | Direct sẵn có và còn quyền, nếu chưa có thì relay ngay | Probe LAN hoặc Tailscale đã cho phép song song | Relay khi direct rớt, cache nếu cả hai rớt |

SSH không tự cài binary hay chấp nhận host key mới. Kiểm tra version remote, đề xuất cài qua kênh được duyệt nếu thiếu. Bind local forward vào loopback, không bật agent forwarding. Tailscale có thể tự chuyển qua relay của nó, xem [các loại kết nối](https://tailscale.com/docs/reference/connection-types). Nhãn UI ghi Tailscale khi chưa biết đường vật lý.

Không dùng preview signaling hoặc STUN trong private v1. Không dò địa chỉ bất kỳ do Cloud cấp. Chỉ thử endpoint thuộc transport đã cho phép và ràng buộc danh tính host. Tên LAN từ discovery không đủ để tin cậy. Không tự động kết nối tới host khác khi trùng hostname.

## State machine

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Connecting: Có demand
    Connecting --> Authenticating: Kết nối thành công
    Authenticating --> Resuming: Principal hợp lệ
    Resuming --> Live: Bắt kịp mốc đã chụp
    Live --> Switching: Candidate đã xác thực
    Switching --> Live: Chọn một nguồn
    Connecting --> Backoff: Lỗi tạm thời
    Resuming --> Backoff: Mất mạng
    Live --> Backoff: Socket chết
    Backoff --> Connecting: Timer hoặc online
    Authenticating --> Blocked: Mất quyền
    Live --> Blocked: Revoke
    Blocked --> Connecting: Có grant mới
    Live --> Idle: Không còn demand
```

Route có generation tăng đơn điệu trên client. Mọi callback, kể cả timer, mang generation. Bỏ callback cũ trước khi ghi cache hay hiện UI. Khi đang Switching vẫn giữ đường cũ làm nguồn chính cho đến khi chuyển xong. Chỉ giao thức hiển thị được chồng hai subscription ngắn hạn. Command có một nguồn phát duy nhất.

### Handoff có kiểm soát

1. Kết nối candidate, xác minh chứng chỉ, peer, grant, account và binding. Không đổi nguồn khi capability thiếu hoặc host_epoch khác.
2. Chụp cursor bền L và bộ nhận draft hiện tại. Subscribe candidate từ L, lấy watermark H. Đưa row qua cùng bộ giảm trạng thái, dedup theo seq. Nếu candidate đứng sau UI thì chờ đến khi bằng hoặc cao hơn mốc hiện tại. Nếu phiên cũ đã chết vẫn giữ nội dung mới nhất và báo đang bắt kịp.
3. Khi candidate có chuỗi liên tục, đồng bộ overlay bằng revision hoặc draft.snapshot. Đổi nguồn chính nguyên tử, tăng generation, gửi unsubscribe cho đường cũ. Kết nối Cloud vẫn giữ control và backup.
4. Nếu probe thất bại, bỏ candidate và giữ route tốt. Nếu đang chờ ACK lệnh, hỏi trạng thái bằng cùng command_id trước khi retry. Hủy subscription cũ dù peer không trả lời sau deadline.
5. Chống chuyển qua lại khi sóng yếu bằng thời gian ổn định tối thiểu trước khi nâng cấp, backoff riêng cho probe. Không trì hoãn quay lại relay khi direct đã hỏng. Test lúc hai đường trả seq đảo thứ tự.

## Giới hạn và công bằng

Các số là cấu hình đầu cho benchmark, không phải cam kết sản phẩm. Chọn giá trị nhỏ hơn giữa khả năng hai đầu. Giới hạn phiên theo user và toàn tiến trình trước khi cấp bộ nhớ.

| Tài nguyên | Điểm bắt đầu | Khi đạt ngưỡng |
|---|---:|---|
| Frame JSON sau giải mã | 256 KiB | Từ chối trước cấp phát lớn, chia trang và tách nội dung lớn |
| Chunk dữ liệu replay | 32 KiB | Xen kẽ control giữa các chunk. Nội dung quá frame đi bằng HTTP có kiểm quyền |
| Queue gửi mỗi connection | 2 MiB | Dành 64 KiB cho control, tạm dừng replay, gộp draft |
| Credit ban đầu mỗi stream dữ liệu | 64 KiB | Hết credit thì không đọc thêm từ nguồn đó. Frame lớn hơn credit phải chia ở tầng truyền |
| Budget replay | 128 row hoặc 1 MiB tổng mã hóa | Quá một trong hai thì snapshot rồi resume |
| Draft chat đang xem | 33–50 ms | Giữ bản mới nhất theo turn. Chuyển snapshot nếu không nối được offset |
| Heartbeat Cloud | 20 giây khi không có traffic | Đóng kênh hết hạn theo giới hạn quyền 60 giây, kiểm tra ngay khi resume |

Mux tách ba hàng. Control gồm revoke, auth, cancel, grant và ACK. Live gồm draft, message và tương tác tại foreground. Background gồm lịch sử và catch-up. Luôn xét control trước, giới hạn tốc độ control từ peer, rồi luân phiên live và background theo byte. Đề xuất tỷ lệ thử 4 phần live với 1 phần nền khi cả hai có dữ liệu. Mỗi stream chỉ lấy một chunk mỗi lượt để chat nhiều output không chiếm writer. Không chờ IO dưới lock toàn connection. Không tạo task hoặc channel vô hạn cho từng row. Nếu control không đi được trong ngân sách, đóng phiên và resume. Dữ liệu bền đọc lại từ DB. Không bỏ qua revoke hoặc coi thiếu ACK là thành công.

Một transport chunk mang ID frame, vị trí và kích thước tổng giới hạn. Trả credit khi đã chuyển chunk sang buffer ráp frame có quota riêng. Nếu chỉ trả khi ráp đủ frame lớn hơn cửa sổ sẽ deadlock. Giới hạn tổng số byte ráp dở, timeout và hủy khi đổi generation. Không phụ thuộc vào tính toàn vẹn của chunk từ peer. Kiểm thứ tự, độ dài, schema và thẩm quyền sau khi ráp.

## Hồi phục kết nối

- Retry lỗi mạng với jitter và backoff tăng dần từ 250 ms tới 16 giây. Chỉ một reconnect owner cho mỗi đích. Khi offline theo OS, park và nhận network change. Không đánh thức 80 chat cùng lúc. Tôn trọng Retry-After và quota. Sai quyền chuyển Blocked.
- Khi app mobile vào nền, ghi cursor đã apply và draft người dùng, hủy probe và dừng observer không cần thiết. Không dựa vào việc OS giữ socket sống. Khi quay lại, check session, revoke, presence, danh mục rồi chat foreground. Push chỉ là gợi ý đánh thức, không mang prompt.
- Khi VPS deploy, gửi goaway có thời gian drain. Không nhận command mới trên kết nối đang drain. Cho phép ACK đã commit đi hết, rồi reconnect có jitter. Hết thời gian thì đóng và tra trạng thái.
- Metrics dùng route, lý do đóng, byte, độ sâu hàng và thời gian await. Không lấy user ID hay chat ID làm label cardinality cao. Phân biệt thời gian đợi tạo subscription với thời gian truyền và render.

## Vị trí refactor

[WsBinConnector](../../../../crates/sync/src/chat_client.rs#L159) lấy socket permit. Thay bằng connector ảo chỉ giải quyết phần dial. [DocHost](../../../../crates/engine/src/doc_host.rs) còn điều phối admission riêng và [mux preview](../../../../crates/preview/src/mux.rs) có slot stream hữu hạn. V1 tách scheduler Cloud mới khỏi chat2 legacy theo profile. Không tăng permit hay bỏ giới hạn toàn cục cho mọi protocol. Giữ tính năng preview cũ hoạt động riêng cho đến khi có parity test.
