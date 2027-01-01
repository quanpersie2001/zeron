# Các luồng nhìn từ người dùng tới storage

[Trang đầu](README.md) · [Quyền](spec/auth.md) · [Định dạng frame](spec/wire.md) · [Phục hồi](spec/sync.md)

Ví dụ xuyên suốt dùng Mac M, PC P, điện thoại V và tài khoản U. M giữ repo A và chat C. P giữ repo B. Các ca độc lập có thể đặt chính sách khác nhau cho A và B. Riêng F4–F5 dùng C đã bật Cloud, với quyền Cloud trên cả hai route. Mã ngắn chỉ dùng cho fixture. Địa chỉ và ID thật do runtime cấp.

## F1. Mở lần đầu, dùng ngay trên Mac

1. Launcher tạo hoặc mở profile local có ID ổn định. Engine kiểm tra schema và phục hồi journal trước khi mở IPC. Màn hình đầu có Continue locally, Sign in with Google, Sign in with GitHub, Pair device và Connect via SSH trên desktop.
2. Chọn local rồi mở A. Quy tắc mặc định là local. M tạo C, ghi lệnh, chạy harness và gửi update qua IPC. Không cần kiểm tra token của Koala để render sidebar hay chạy provider đã cấu hình.
3. Người dùng login sau đó. UI bổ sung tài khoản U và danh mục Cloud. Project A vẫn ở local. Nếu tên A trùng một project Cloud thì hiển thị nguồn cạnh tên. Không join bằng tên hoặc đường dẫn.
4. Nếu bắt đầu login rồi đóng trình duyệt, hủy giao dịch sau TTL, xóa verifier tạm. Giữ chat và lượt chạy đang mở. Đăng nhập Koala không thay đổi đăng nhập Codex, Claude hay Pi.

## F2. Ghép điện thoại riêng

```mermaid
sequenceDiagram
  actor User as Chủ máy
  participant M as Host M
  participant V as Viewer V
  User->>M: Chọn A và cấp quyền xem
  M-->>User: QR có fingerprint và mã một lần
  User->>V: Quét QR
  V->>M: Mở TLS và đối chiếu fingerprint
  V->>M: Trình mã và khóa thiết bị
  M-->>User: Xác nhận tên, mã đối chiếu, A và quyền
  User->>M: Duyệt
  M->>M: Tiêu thụ mã và lưu grant nguyên tử
  M-->>V: Trả grant và thông tin phiên
  V->>M: Subscribe C
  M-->>V: Tail và cursor
```

Nếu hai máy quét đồng thời, chỉ giao dịch được duyệt thành công có grant. Nếu rớt mạng sau duyệt, V chứng minh sở hữu khóa đã ghép để reconnect, không dùng lại QR. Khi fingerprint thay đổi, ngắt và hiển thị yêu cầu xác minh lại. Không tự chuyển tới relay. V chỉ có quyền xem, nút gửi giải thích cách xin quyền chạy.

Với Tailscale, chọn hostname tailnet thay cho địa chỉ LAN. Với SSH trên desktop, xác nhận host key, mở forward loopback tới gateway của M rồi làm cùng thủ tục xác nhận. Đóng tunnel khi profile bị ngắt. Không đưa khóa SSH vào Koala Cloud.

## F3. Login và tải lịch sử lần đầu

1. V đăng nhập theo [OAuth native](spec/auth.md). VPS trả session gắn thiết bị. Client mở cache theo server và user đã xác minh, sau đó subscribe danh mục từ cursor cũ nếu có.
2. Lần đầu chưa có cursor. VPS trả snapshot danh mục tại S cùng token phân trang. Client ghi các trang vào vùng tạm của đúng phiên, đưa lên UI theo trang và thay thế cache hoàn chỉnh khi trang cuối tới. Replay mọi thay đổi sau S. Khi snapshot hết hạn trước trang cuối thì bỏ vùng tạm và bắt đầu lại.
3. M bật Sync cho A, chọn phạm vi lịch sử và file. Bước xem trước hiển thị số chat, dung lượng, dữ liệu loại trừ, server đích và thông báo nội dung prompt có thể chứa bí mật. M xác nhận rồi đăng ký project và chat. Đẩy baseline trước, sau đó thay đổi đang phát sinh.
4. P vừa đăng nhập thấy A và mốc cập nhật. Nếu M đang ngủ, P mở C bằng snapshot đã ACK, có nhãn “Bản sao · lần cuối 21:45”. Chưa có baseline thì hiển thị “Đang chờ máy chủ tải lịch sử”, không hiển thị chat trống như đã sync xong.
5. Khi M online, P gửi yêu cầu quyền chạy. M duyệt theo project. Chỉ lúc này P mới điều khiển được agent. Không gắn quyền terminal vào hành động duyệt xem lịch sử.

## F4. Gửi prompt, mất ACK và đổi route

```mermaid
sequenceDiagram
  participant V as Viewer
  participant R as Cloud relay
  participant M as Host
  participant A as Provider
  V->>V: Lưu intent K và nội dung trước khi gửi
  V->>M: Gửi K bằng direct
  M->>M: Kiểm quyền và ghi nhận K bền
  M--xV: ACK bị mất khi đổi Wi-Fi
  M->>A: Bắt đầu lượt T
  V->>R: Hỏi trạng thái K
  R->>M: Forward cùng danh tính
  M-->>R: K đang chạy T
  R-->>V: Gắn bubble cũ vào T
  A-->>M: Delta
  M-->>R: Draft đã lọc
  R-->>V: Hiển thị ngay
  M->>M: Lưu bản chính thức và outbox
  M->>R: Batch 43
  R-->>M: ACK sau DB commit
  R-->>V: Bản bền thay draft
```

ACK nhận tại gateway chỉ nói frame tới VPS. UI giữ “Đang gửi” tới khi host xác nhận. Nếu lệnh chưa có trên host, chỉ gửi lại bằng K với payload cũ khi grant còn hiệu lực và host xác nhận đang trong khoảng dedup. Nếu K không xác định sau crash, hiển thị “Chưa xác minh được lượt chạy” kèm nút đối chiếu lịch sử. Không tạo lệnh mới âm thầm.

## F5. Merge bản bền, draft và lịch sử cũ

- V đã có C tới seq 42. Bản bền T đang có “Chào”. Draft nối “ bạn” ở offset 5 byte UTF-8. V hiển thị “Chào bạn”. Nếu V nhận lại đúng frame do chuyển đường, bỏ qua frame trùng.
- Bản bền 43 chứa “Chào b”, có mốc draft tương ứng. V giữ phần “ạn” khi prefix và revision khớp. Nếu M sửa text khác prefix, hủy phần phủ cũ, lấy draft snapshot và hiển thị bản chính thức trong khi chờ. Không cắt chuỗi ở giữa ký tự UTF-8.
- M sửa message cũ ngoài tail. V nhận invalidation cho vùng lịch sử đó, bỏ trang lỗi thời, giữ vị trí cuộn theo message ID gần nhất còn tồn tại. Khi V tải trang cũ, server trả revision mới. Khi C bị xóa, tombstone chặn snapshot cũ hồi sinh C.

## F6. Mất VPS khi đang dùng hai loại quyền

V có private grant trên A của M và quyền Cloud cho B của P. Khi VPS mất, giữ subscription private của A. B hiển thị thời gian đồng bộ cuối và trạng thái “Đang kết nối lại”. Nếu kênh kiểm soát Cloud hết hiệu lực, từ chối thao tác mới qua quyền Cloud. Engine vẫn hoàn thành lượt local và giữ outbox theo hạn mức. Khi VPS trở lại, xác minh phiên, lấy trạng thái revoke, nối danh mục rồi mới mở lại quyền điều khiển. Không tự cấp cho A quyền đọc B.

## F7. Đổi tài khoản, logout và xóa

| Hành động | Máy hiện tại | Máy khác và VPS |
|---|---|---|
| Logout Cloud | Khóa cache theo user, đóng WSS, dừng worker và hủy callback cũ. Giữ private và local | Thu hồi session này. Lịch sử Cloud còn nguyên |
| Đổi từ U sang U2 | Bắt đầu generation mới, bỏ mọi frame thuộc U kể cả callback trễ | Chỉ subscribe tài nguyên U2. Không chuyển outbox U sang U2 |
| Tắt đồng bộ A | Ngừng tạo batch, vô hiệu hóa tác vụ A đang chờ và gỡ quyền live Cloud cho A | VPS đánh dấu ngừng nhận upload cũ. Bản đã lưu vẫn còn, ghi rõ trên UI |
| Xóa bản Cloud | Xác thực lại, xác nhận server và project. Giữ bản local nếu đã chọn | Phát tombstone, thu hồi link file, dọn object sau thời gian giữ đã công bố |
| Quên cặp riêng | Xóa credential và cache của cặp đã chọn | Thu hồi grant trên host khi có thể. Chỉ xóa tại viewer không thay cho revoke tại host |

Nếu thao tác cần VPS nhưng máy đang offline, hiển thị “Chưa xác nhận trên server”. Dừng upload local ngay. Khi reconnect ưu tiên phát ý định tắt hoặc xóa trước resume. Không tuyên bố xóa dữ liệu từ xa khi chưa có ACK. Máy offline từng tải dữ liệu có thể giữ bản sao cho đến khi nhận thay đổi.
