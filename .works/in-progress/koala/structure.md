# Project structure và ranh giới build

[Trang đầu](README.md) · [Kế hoạch PR](plan.md) · [Thứ tự di chuyển](migration.md)

## Cây dự án đích

Giữ monorepo. Cargo workspace gốc build các thư viện dùng chung, CLI, daemon và backend. Desktop ZGX có workspace và lockfile riêng theo [manifest hiện tại](../../../apps/zgx/Cargo.toml). Chỉ di chuyển vật lý sau khi các mốc chức năng đã qua test. Các file dưới đây mô tả trách nhiệm, không bắt buộc tạo module rỗng trước khi có code.

```text
koala/
├── Cargo.toml, Cargo.lock
├── apps/
│   ├── koala/                         CLI và daemon, hiện là apps/zeron
│   │   └── src/{main.rs,bin/koala-engine.rs}
│   ├── desktop/                       hiện là apps/zgx
│   │   ├── src/                       IPC, rendering và bridge
│   │   └── ui/                        Luau, sign-in, mesh, trạng thái chat
│   ├── ios/                           Swift, Universal Links, Keychain
│   ├── android/                       Kotlin, App Links, Keystore
│   ├── cloud/
│   │   ├── Cargo.toml, Dockerfile
│   │   ├── src/
│   │   │   ├── main.rs, config.rs, state.rs, error.rs
│   │   │   ├── auth/                  google, github, callback, exchange, session
│   │   │   ├── devices/               enrollment, grant, revoke, presence
│   │   │   ├── gateway/               handshake, subscription, relay, heartbeat
│   │   │   ├── sync/                  catalog, rows, apply, replay, snapshot
│   │   │   ├── attachments/           authorize, quota, staging, finalize
│   │   │   ├── db/                    transaction, ownership, repository
│   │   │   └── middleware/            principal, rate limit, trace
│   │   ├── migrations/                PostgreSQL, tách khỏi SQLite
│   │   └── tests/                     account isolation, crash, reconnect
│   └── landing/
├── crates/
│   ├── wire/src/                      DTO truyền mạng có version
│   │   ├── envelope.rs, version.rs, errors.rs
│   │   └── auth.rs, device.rs, command.rs, chat.rs, sync.rs
│   ├── transport/src/
│   │   ├── mux/                       queues, credit, frame limits
│   │   ├── direct/                    LAN, discovery, Tailscale, SSH desktop
│   │   └── cloud/                     WSS, heartbeat, retry, route telemetry
│   ├── engine/src/
│   │   ├── gateway/                   peer identity, pairing, authorization
│   │   ├── projection/                mapping được phép, overlay, revision
│   │   ├── profiles/                  local, cloud, private, migration
│   │   └── sessions/, doc_host.rs, rpc.rs
│   ├── client/src/                    app session, viewer cache, SDK, intent
│   ├── store/src/                     SQLite, migration, journal, outbox, recovery
│   ├── sync/src/                      coordinator, retry, ACK, cursor, replay
│   ├── doc/                           Loro, schema, command ledger
│   ├── proto/, rpc/                   hợp đồng nội bộ và IPC
│   ├── mobile/, mobile-bindgen/       UniFFI và codegen
│   ├── harness/, cli/, mcp/, launch/
│   ├── term/, term-link/, preview/
│   └── …                              rendering, markdown, update, theme
├── infra/vps/
│   ├── compose.yaml, Caddyfile, .env.example
│   └── backup/                        backup và restore drill
├── tests/{fixtures,e2e,perf}/          dữ liệu giả và kịch bản liên process
├── scripts/                            build, release, import, CI
└── docs/                               tài liệu vận hành khi đã phát hành
```

## Hướng dependency cần giữ

| Thành phần | Có thể phụ thuộc | Phải tránh |
|---|---|---|
| wire | serde, kiểu giá trị nhỏ | doc, proto nội bộ, SQL, UI, engine |
| transport | wire, Tokio, thư viện TLS và adapter theo feature | kiểm quyền theo resource, SQL, giải mã Loro |
| store | SQLite, codec lưu trữ, kiểu giá trị | socket, HTTP, task có lifecycle mạng |
| sync | store, wire, transport và trait nhận projection | import engine, UI, provider |
| engine | doc, store, sync, transport, rpc, harness | gọi backend bằng credential mặc định ngầm cho local |
| client | wire, transport, sync, store và viewer adapter | engine, chạy provider hay shell trên mobile |
| apps/cloud | wire, transport theo feature server, Axum, DB | engine, harness, doc, khóa SSH, bindings UI |
| mobile | client, codec hiển thị, UniFFI | tự triển khai lại giao thức mạng trong Kotlin hay Swift |

Engine triển khai producer đọc document và dựng DTO. Sync nhận batch đã lọc qua interface và báo ACK qua storage. Nếu cần share type, hạ kiểu giá trị xuống wire hoặc định nghĩa trait ở tầng sử dụng. Không thêm dependency vòng. Route policy chung nằm ở transport. Client chọn profile, cung cấp thông tin route được phép. Gateway host xét quyền cuối cùng.

## Thay đổi ít nhất để bắt đầu

| Nguồn hiện tại | Đích | Cách chuyển |
|---|---|---|
| [apps/zeron](../../../apps/zeron/Cargo.toml) | apps/koala | Giữ hai entrypoint. Rename riêng sau khi launcher, updater và CI hỗ trợ |
| [ClientConfig](../../../crates/client/src/config.rs) và [mobile FFI](../../../crates/mobile/src/client_ffi/types.rs) | profile và credential theo từng nguồn | Thêm API tạo client cho Local, Paired, Account. Adapter cũ chỉ phục vụ nguồn cũ |
| [RPC caller](../../../crates/rpc/src/caller.rs) | gateway bắt buộc principal | Duy trì IPC local có xác thực riêng. Không dùng context ngầm để cho qua listener mạng |
| [Chat client](../../../crates/sync/src/chat_client.rs) và [mux](../../../crates/preview/src/mux.rs) | transport | Tách framing và byte budget trước, chạy loopback test. Không nhúng scheduler cũ vào mỗi virtual stream |
| [Store](../../../crates/sync/src/store.rs) và [recovery](../../../crates/sync/src/store_recovery.rs) | store | Chuyển từng cụm có test DB cũ, re-export tạm từ sync, không đổi định dạng DB cùng PR tách crate |
| [Terminal remote](../../../crates/term-link/src/remote.rs) | adapter cho transport | Giữ terminal seq riêng, không cho byte đầu vào chạy lại như chat replay |
| [Edge Env](../../../edge/src/env.ts) | apps/cloud hoặc hạ tầng ngoài | Liệt kê route auth, phòng, blob, push, release, website và admin. Thay từng trách nhiệm, giữ release feed cho bản cũ |

## Artifact, cấu hình và CI

- Gói desktop chứa engine và CLI đúng version. Build desktop bằng manifest riêng. Headless chạy được không có GPU hoặc GUI. Mobile nhận bindings sinh từ Rust, CI so diff với bản sinh lại. Rà mã sinh trước khi đổi tên symbol.
- Chỉ build Cloud trong image Linux, chạy không đặc quyền. Docker build context tại gốc repo vì path dependency. Loại file môi trường, DB, log, profile, git metadata và artifact cá nhân khỏi context. Không bake secret vào layer.
- Chạy test theo package có thay đổi. Với wire và transport, luôn chạy matrix client N và N−1 với server N, kiểm tra negotiated version trước payload mới. Kiểm tra cây dependency cho từng target riêng để feature desktop không lọt vào mobile hoặc Cloud.
- Ở manifest hiện hành, dùng `cargo metadata --no-deps --format-version 1` tại gốc và `cargo metadata --manifest-path apps/zgx/Cargo.toml --no-deps --format-version 1` để lấy package thật. Các package mới sẽ chỉ chạy được sau PR tương ứng. Đặt fixture trong tests/fixtures và script liên process trong tests/e2e. Cargo integration test thuộc tests của từng package.

## Dữ liệu runtime

```text
<data_dir>/
  local/<profile_id>/                 DB, journals, uploads
  accounts/<server_id>/<user_id>/     DB, cache, cursor, outbox
  paired/<host_fingerprint>/          cache và grant ID
  logs/                               log đã lọc theo profile
  migration/                          manifest, checkpoint và báo cáo
```

Server ID lấy từ cấu hình đã xác minh, không dùng chuỗi hostname thô làm đường dẫn. Một host có thể có nhiều project độc lập. Khi bật Cloud cho project local, xác lập binding và mirror riêng, giữ DB nguồn duy nhất cho chat đang chạy. Không mở hai engine ghi cùng một chat. Private cache tách khỏi cache tài khoản kể cả khi cùng máy vật lý. Khóa và refresh token ở kho bảo mật hệ điều hành, DB chỉ giữ tham chiếu. Xem [migration](migration.md) cho trường hợp store cũ.
