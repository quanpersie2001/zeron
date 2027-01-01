# Koala — cấu trúc repo đích

Thiết kế đi cùng [Koala Cloud và kết nối trực tiếp](koala-cloud-mesh-vi.md). Cây dưới đây mô tả đích sau migration, chỉ liệt kê các phần chính. Các tên koala-* chưa phải build target hiện hành.

## Một repo, hai nơi chạy

Máy người dùng chạy koala-engine, giao diện và CLI. VPS chạy koala-cloud. Có thể cài thêm koala-engine trên một VPS làm host cá nhân bằng tài khoản hệ điều hành riêng. Không cho backend Cloud nạp engine hay truy cập credential của host.

```text
koala/
├── Cargo.toml                       # Cargo workspace cho core, CLI, engine và Cloud
├── Cargo.lock
├── apps/
│   ├── koala/                       # Đóng gói CLI và daemon như apps/zeron hiện tại
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── main.rs              # koala
│   │       └── bin/koala-engine.rs  # koala-engine
│   ├── desktop/                     # apps/zgx, giữ Cargo workspace và lock riêng
│   │   ├── Cargo.toml
│   │   ├── src/                     # Cầu nối Rust, IPC, rendering
│   │   └── ui/                      # Luau, gồm Settings và Mesh & pairing
│   ├── ios/                         # Swift
│   ├── android/                     # Kotlin
│   ├── cloud/                       # koala-cloud, một binary trên VPS
│   │   ├── Cargo.toml
│   │   ├── src/
│   │   │   ├── main.rs
│   │   │   ├── config.rs
│   │   │   ├── auth/                # Google, GitHub, PKCE, session, revoke
│   │   │   ├── devices/             # Device directory, grants, presence
│   │   │   ├── gateway/             # WSS, subscriptions, chuyển tiếp RPC
│   │   │   ├── sync/                # Account cursor, chat rows, ACK, replay
│   │   │   ├── attachments/         # Kiểm quyền và hạn mức file
│   │   │   └── db/                  # PostgreSQL
│   │   ├── migrations/              # SQL của Cloud
│   │   ├── tests/                   # OAuth, cách ly tài khoản, replay, revoke
│   │   └── Dockerfile
│   └── landing/                     # Website nếu tiếp tục sử dụng
├── crates/
│   ├── proto/                       # Kiểu dữ liệu nội bộ engine, IPC
│   ├── wire/                        # Kiểu dữ liệu được phép truyền ra mạng, có version
│   ├── transport/                   # Framing, mux, flow control, kết nối và reconnect
│   ├── rpc/                         # IPC và dispatch nội bộ
│   ├── engine/                      # Điều phối agent, kiểm quyền, ghi dữ liệu
│   │   └── src/
│   │       ├── gateway/             # Xác minh peer, pairing và allowlist RPC
│   │       └── projection/          # Lọc doc thành wire message và draft
│   ├── harness/                     # Codex, Claude, Pi và adapter khác
│   ├── doc/                         # Loro, transcript, command ledger
│   ├── store/                       # SQLite, snapshot, journal, outbox và migration local
│   ├── sync/                        # Upload, retry, replay, checkpoint phía thiết bị
│   ├── client/                      # Viewer, profile, chọn route, cache, subscription
│   ├── mobile/                      # UniFFI cho Swift/Kotlin
│   ├── mobile-bindgen/              # Sinh bindings
│   ├── cli/                         # Lệnh CLI
│   ├── term/                        # Terminal
│   ├── term-link/                   # Terminal stream
│   ├── preview/                     # Preview và WebRTC hiện hữu
│   ├── mcp/
│   └── …                            # Markdown, render, theme, launch, update, v.v.
├── infra/
│   ├── vps/
│   │   ├── compose.yaml             # Caddy, koala-cloud, PostgreSQL
│   │   ├── Caddyfile
│   │   ├── .env.example             # Chỉ tên biến và giá trị mẫu
│   │   └── backup/                  # Backup và thử restore
│   └── ci-cache/
├── tests/
│   ├── fixtures/                    # Dữ liệu giả, phiên bản giao thức cũ
│   ├── e2e/                         # Script chạy nhiều process và đổi route
│   └── perf/                        # Stream, cold open, nhiều chat
├── scripts/                         # Build, release, bindgen, migration
└── docs/
    ├── architecture/
    ├── operations/
    └── research/
```

## Ranh giới phụ thuộc

- **wire** chỉ chứa DTO, mã lỗi, version và capability. Không phụ thuộc proto nội bộ, Loro, SQL, engine hay provider. Không serialize RunRequest, đường dẫn nội bộ hoặc credential vào DTO. Dùng fixture để kiểm tra tương thích giữa các phiên bản. Chỉ những trường được phép xuất hiện trong payload.
- **transport** phụ thuộc wire. Mux cấp quota theo byte, ưu tiên lệnh và chat foreground. Adapter SSH và phát hiện LAN nằm phía thiết bị. Tách bằng Cargo feature để Cloud không kéo SSH, discovery, UI hay WebRTC vào binary.
- **Cloud** chỉ dùng wire và phần transport cần cho server trong số các crate nghiệp vụ. Cloud nhận bản sao đã lọc và chuyển tiếp yêu cầu. Agent chỉ được thực thi bởi host. Mọi truy vấn Cloud giới hạn theo user_id từ phiên xác thực.
- **engine** nắm quyền chính thức của chat. gateway xác thực và kiểm quyền trước khi gọi RPC. projection chuyển dữ liệu nội bộ sang DTO. Các crate bên dưới không import engine. Engine điều phối ghi doc, dấu dirty và tạo batch từ bản bền. sync chỉ gửi batch đã được lọc cho profile bật Cloud.
- **store** sở hữu transaction, migrations và backup SQLite. Dữ liệu local, Cloud theo server/user, cặp riêng theo fingerprint dùng root tách biệt. Tài khoản đổi không được xóa cache ghép riêng. Không dùng thứ tự delta SQLite làm cursor mạng.
- **client** có thể xem remote host mà không kéo harness hoặc engine vào mobile. Desktop dùng IPC tới engine cục bộ để điều phối remote. Mobile qua mobile → client. Hai phía dùng chung wire, transport và quy tắc resume trong sync. Cặp riêng không gọi endpoint Cloud.
- **Tests**. Test Rust của từng package ở cạnh package đó. tests/e2e và tests/perf ở root là script chạy ngoài Cargo. Đặt CI kiểm tra cây dependency bằng cargo tree cho koala-cloud và mobile, build desktop theo manifest riêng.

## Các luồng đại diện

1. Gửi prompt từ điện thoại. Swift/Kotlin → mobile → client → transport qua direct hoặc Cloud → engine/gateway kiểm quyền và command_id → engine → harness.
2. Chữ đang stream. harness → engine/projection lọc draft → viewer đang mở. Khi commit, doc và store giữ trạng thái bền. Với chat bật sync, worker tạo batch có sequence và outbox → sync → cloud/sync → PostgreSQL → ACK. Draft không phải bản ghi lịch sử.
3. Máy mới đăng nhập. client → cloud/auth → danh mục tài khoản và tail đã lưu. Khi host online, quyền thực thi được xét riêng. Nếu host ngủ, viewer giữ draft local.

## Chuyển đổi theo PR có thể kiểm chứng

| Bước | Đổi gì | Điều kiện hoàn thành |
|---|---|---|
| 1 | Tách root profile, bảo vệ cache mobile, bỏ ràng buộc org khỏi runtime mới, thêm trace | Đổi tài khoản không mất dữ liệu, local chạy được khi chặn Cloud |
| 2 | Thêm wire và gateway phía host, truyền principal tường minh | Chặn RPC ngoài allowlist, test DTO không lộ trường nội bộ |
| 3 | Thêm transport, private pairing và draft foreground | Ghép riêng hoạt động khi chặn Cloud, 80 chat không tạo 80 socket |
| 4 | Tách store từ crates/sync theo từng module, dùng re-export tạm để giảm sửa call site | Mở được DB cũ, phục hồi khi crash giữa commit và ACK |
| 5 | Thêm apps/cloud và infra/vps, bật Google/GitHub, sync bản sao, relay | Hai user cách ly, thiết bị mới đọc được lịch sử khi host tắt, restore thành công |
| 6 | Đổi tên package và app, cập nhật CI, installer, URI, bindgen và tài liệu | Release thử trên desktop/mobile, có đường rollback và giữ dữ liệu cũ |

Không xóa toàn bộ edge theo một PR. Kiểm kê riêng auth, registry, chat, push, release, update, website và admin. Chỉ bỏ từng route sau khi có nơi thay thế hoặc xác nhận ngừng tính năng. Giữ apps/admin-web, apps/www-redirect và hạ tầng phát hành hiện có đến khi kiểm kê xong. Chuyển brand hiển thị độc lập với bundle ID, keychain, định danh ký, đường dẫn và dữ liệu cũ.
