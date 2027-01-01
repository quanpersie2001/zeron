# Auth · Tài khoản, phiên và quyền điều khiển

[Trang đầu](../README.md) · [F1–F3](../flows.md) · [Hợp đồng](wire.md) · [Kiểm thử](../verification.md)

## 1. Ba danh tính có vòng đời riêng

- **Người dùng Cloud** có user_id do Koala cấp. Google và GitHub cung cấp bằng chứng danh tính. Một người có thể liên kết cả hai sau khi chứng minh quyền sở hữu. Không có bước chọn tổ chức.
- **Cài đặt thiết bị** có khóa riêng trong Keychain, Keystore hoặc kho bí mật của hệ điều hành. Đăng ký Cloud tạo device_id thuộc user_id. Tách khóa hoặc namespace theo server và tài khoản. Cùng laptop đăng nhập U2 không thừa hưởng grant U. Khi khóa bị mất, cấp định danh mới và duyệt lại.
- **Peer private** nhận grant từ chính host. Dùng khóa tách khỏi danh tính Cloud. Không cần session, DNS hay signaling Koala. Danh sách thiết bị có thể gộp để hiển thị khi đã xác minh liên hệ, nhưng không hợp nhất quyền.

Đăng nhập provider AI thuộc engine. Không tái sử dụng GitHub token đăng nhập Koala để clone repo. Không đưa token AI, SSH hay secret Cloud vào payload chat.

## 2. OAuth trên desktop và mobile

Có hai lần đổi mã. Provider trả mã cho VPS. VPS trả mã Koala dùng một lần cho app. Cả hai dùng state riêng. Client secret chỉ ở VPS. Dùng thư viện OIDC/OAuth và thư viện PKCE đã kiểm chứng. Dùng trình duyệt hệ thống theo [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252) và khuyến nghị chống đánh cắp mã trong [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700).

```mermaid
sequenceDiagram
  participant C as App
  participant B as Trình duyệt
  participant K as Koala Cloud
  participant I as Google hoặc GitHub
  C->>C: Tạo verifier, app_state, khóa thiết bị
  C->>K: POST /v1/auth/start
  K-->>C: URL giao dịch ngắn hạn
  C->>B: Mở URL
  B->>I: Điều hướng qua Koala với provider_state
  I-->>K: HTTPS callback code và provider_state
  K->>I: Đổi mã và xác minh danh tính
  K-->>B: Redirect tới đích đã ràng buộc
  B-->>C: Koala code và app_state
  C->>K: POST /v1/auth/exchange với verifier và proof
  K-->>C: Session, user và device
```

1. App lưu tạm verifier, app_state, provider đã chọn và generation. Gửi challenge S256, public key và loại callback tới start. Backend chọn redirect từ danh sách tĩnh. Mobile dùng HTTPS Universal Links/App Links đã xác minh. Desktop mở loopback cổng ngẫu nhiên chỉ trên 127.0.0.1 với path cố định rồi đóng listener khi xong. Không nhận tùy ý return URL.
2. VPS tạo giao dịch một lần gắn provider, mục đích login/link, challenge, fingerprint khóa và đích trả về. TTL khởi điểm 5 phút. Tạo state và verifier phía provider riêng khi provider hỗ trợ PKCE, nonce cho Google. Callback xác nhận provider và tiêu thụ state nguyên tử. Callback trùng, sai đích, hết hạn hoặc cancel không tạo phiên.
3. Google yêu cầu openid, email và profile nếu UI cần. Xác minh chữ ký, issuer, audience, exp, nonce và lấy sub theo [Google OIDC](https://developers.google.com/identity/openid-connect/openid-connect). GitHub dùng flow [OAuth app](https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps), lấy ID số ổn định từ GET /user. Chỉ xin thông tin cần cho login. Hỗ trợ email private hoặc thiếu. Bỏ access token của provider khi lấy xong danh tính.
4. VPS trả mã Koala một lần, TTL đề xuất 60 giây. Chỉ mã ngắn hạn và app_state được quay về callback. Xóa query khỏi log, tránh script bên thứ ba trên trang callback. App kiểm app_state và generation, gửi verifier kèm bằng chứng sở hữu khóa ràng buộc với challenge của giao dịch qua cơ chế chuẩn do thư viện cung cấp.
5. Trong một transaction, kiểm tra mã còn hạn, chưa dùng, đúng intent, verifier và thiết bị. Resolve identity, tạo hoặc tìm user, ghi device và session, đánh dấu tiêu thụ. Nếu exchange thành công nhưng client mất response, bắt đầu lại login, không cho dùng lại code. Unique provider + subject ngăn tạo user thứ hai khi callback đồng thời.
6. App chỉ đổi trạng thái signed-in sau khi lưu token thành công. Lỗi ghi keychain thì hủy session mới nếu liên lạc được và dọn state tạm. Callback tới sau logout không được chọn lại profile.

### Liên kết và gỡ provider

Thực hiện từ Account Settings sau đăng nhập lại gần đây. Lưu intent link, user_id và session_id trên server. Cùng user thì trả thành công idempotent. Nếu provider đã thuộc user khác, trả 409 identity_already_linked, không trộn project hay hiển thị email tài khoản kia. Không cho unlink phương thức cuối. Thay email hoặc tên GitHub không tạo identity mới.

### CLI/headless

Nếu có trình duyệt local, dùng loopback. Cho máy không có browser, ưu tiên ghép qua SSH khi không cần Cloud. Tính năng đăng nhập Cloud headless có thể bổ sung sau vertical slice desktop. CLI tạo yêu cầu gắn khóa thiết bị, nhận verification URL, user code để nhập trên máy tin cậy và device code bí mật để poll. Hiển thị tên máy, tài khoản, quyền và mã khớp trước khi duyệt. Poll tuân thủ interval, xử lý pending, slow_down, denied, expired và approved. Chỉ máy giữ device code và khóa mới đổi lấy session một lần. Không cấp quyền điều khiển host khác theo approval đăng nhập.

## 3. Hợp đồng phiên

| Vật mang quyền | Ai kiểm tra | Vòng đời thử nghiệm |
|---|---|---|
| Access token Koala | API và gateway, issuer và audience đúng server, sub, device, session, exp | 15 phút. Renew qua WSS trước hạn với jitter |
| Refresh token opaque | Backend lưu hash và family theo thiết bị | 30 ngày tối đa cho family, xoay mỗi lần dùng |
| Quyền Cloud trên host | Gateway host kiểm whitelist scope và grant version theo project | Chỉ cho thao tác khi kênh điều phối còn fresh, giới hạn 60 giây từ lần xác nhận sống gần nhất |
| QR private | Host xác minh mã, khóa và fingerprint | Một lần, 5 phút, khóa offer sau 5 lần sai. Hủy offer trước khi phát mã mới |
| Grant private | SQLite tại host và xác thực peer qua TLS | Tới khi chủ host thu hồi, khóa bị thay hoặc hết hạn được cấu hình |

Các TTL là giá trị khởi điểm để thử nghiệm. Không yêu cầu VPS cấp lại token cho từng phím terminal. WSS dùng header Authorization cho client native, bỏ query token. Khi renew, phải cùng user, device và session. Token hết hạn mà chưa renew thì dừng RPC mới và đóng phiên. Đừng để một stream cũ sống vô hạn sau revoke.

**Refresh cạnh tranh.** Một tác vụ refresh duy nhất trên mỗi profile, dùng khóa liên process hoặc giao cho daemon. Các request khác chờ kết quả. Server khóa bản ghi session, tiêu thụ hash hiện tại, ghi hash mới và đánh dấu lần dùng cũ trong cùng transaction. Nếu token đã dùng bị phát lại, thu hồi family và yêu cầu đăng nhập lại. Khi response refresh bị mất, bản đầu ưu tiên đăng nhập lại thay cho retry mù. Test khi mobile ngủ giữa rotate và lưu token.

**Thu hồi.** VPS vô hiệu session hoặc grant, tăng version, ghi sự kiện cùng transaction rồi ngắt các subscription bị ảnh hưởng. Host dừng nhận lệnh, đóng terminal đang mở qua grant đó, kiểm tra lại quyền job chưa dispatch. Agent đã chạy có thể đã tạo side effect. Không báo đã undo. Khi mất WSS, dừng cấp mới ngay khi phát hiện, timeout tối đa theo bảng trên, không giữ quyền bằng ping từ peer. Sau reconnect tải danh sách quyền hiện hành trước khi mở stream nhạy cảm. Với direct dùng quyền Cloud, xác minh ticket giới hạn host, client key, grant, project và exp, kết hợp thông tin revoke mới nhất. Không trộn grant private vào quyết định này.

## 4. Ma trận quyền tại gateway

| Thao tác | Điều kiện tối thiểu | Mất quyền giữa phiên |
|---|---|---|
| Xem bản sao Cloud | Session U hợp lệ và bản ghi thuộc U | Ngắt subscription, khóa cache khi logout |
| Xem trực tiếp hoặc lấy lịch sử private | Grant view trên host và project | Ngừng xuất dữ liệu tới peer |
| Gửi, sửa, steer, cancel lượt agent | Grant run và policy host cho phép | Từ chối thao tác mới, không tự hủy lượt đang làm việc |
| Xem file hoặc ghi file | Grant files.read hoặc files.write đúng root được phép | Ngắt stream và dọn upload chưa finalize |
| Terminal | Grant terminal và mở phiên có chủ sở hữu | Đóng đường điều khiển, không phát lại input |
| Approval | Grant approve và request còn mở, đúng turn | Không nhận quyết định cũ, không tự approve |
| Duyệt thiết bị và nâng quyền | Chủ host tại máy trong MVP | Xác nhận lại tại host |

Run có thể dẫn tới thực thi mã, cần ghi rõ ngay trong hộp thoại. Gateway tự resolve cwd, sandbox, harness và quyền theo cấu hình host. Không nhận thay đổi chính sách qua DTO prompt. Kiểm root sau khi chuẩn hóa đường dẫn và xử lý symlink bằng cơ chế filesystem an toàn. Không cho method chưa khai báo đi xuyên RPC. Nếu task con không có principal được truyền tường minh, từ chối trước dispatch. Log ID rút gọn và kết quả, không log nội dung.

## 5. Thiết lập phiên direct và relay

**Direct dùng quyền Cloud.** Viewer yêu cầu ticket qua POST /v1/hosts/{id}/tickets với project, loại thao tác và ID grant. Backend chỉ cấp cho thiết bị đúng phiên và grant còn hiệu lực. Ticket có audience là host đích, giới hạn quyền là giao của yêu cầu và grant, ràng buộc khóa thiết bị và có TTL tối đa 5 phút trong thử nghiệm. Ticket không thay thế kiểm tra trạng thái thu hồi trong bảng trên. Viewer xác minh danh tính host. Host xác minh viewer sở hữu khóa bằng xác thực hai chiều của thư viện TLS. Hết hạn mà chưa renew thì chặn gửi mới. Không dùng access token cho API làm ticket peer.

**Relay dùng quyền Cloud.** Gateway gắn danh tính từ connection đã xác thực, kiểm tra cặp viewer và host cùng user và scope được phép. Không tin phần sender do viewer truyền. Host xác minh ràng buộc grant với stream và kiểm lại tại lúc nhận lệnh. Relay mang request_id và command_id nguyên vẹn. Không ghi các byte relay vào chat_rows. Dữ liệu bền đi bằng upload từ host.

**Direct private.** Lần đầu, fingerprint trên QR ràng buộc kết nối TLS với host. Sau phê duyệt, host lưu khóa peer cùng grants và trả credential client tương ứng với khóa đó. Những lần sau kiểm chứng khóa hai chiều bằng thư viện TLS và tra grant local. Revoke chính xác ID của cặp. Không có nhánh tự suy ra quyền từ IP LAN, tài khoản SSH, việc cùng tailnet hay trùng tên máy.

## 6. Tình huống ngoài đường chuẩn

- Hai máy quét QR cùng lúc. Owner chọn một khóa, chỉ một grant commit. Nếu người dùng bấm từ chối thì hủy offer. Địa chỉ mDNS chỉ hỗ trợ tìm host. Không tin hostname để tự duyệt.
- Đổi máy hoặc cài lại. Máy mới nhận lịch sử Cloud theo session mới, cần chủ host duyệt lại quyền chạy. Hủy thiết bị cũ trong Settings. Không cho phục hồi private grant chỉ bằng tên máy.
- Logout offline. Xóa quyền dùng local của session, khóa cache, đánh dấu chưa xác nhận revoke trên server. Cho phép chủ tài khoản revoke từ thiết bị khác. Logout không thay cho thu hồi cặp riêng.
- Không giữ email đăng nhập, mã QR, token, prompt hay URL callback đầy đủ trong trace. Dùng ID không chứa bí mật để đối chiếu với [ca A và G](../verification.md).
