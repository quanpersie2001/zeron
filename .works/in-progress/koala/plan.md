# Kế hoạch triển khai tăng dần

[Roadmap Koala](roadmap.md) · [Roadmap chung](../roadmap.md)

[Trang đầu](README.md) · [Cấu trúc](structure.md) · [Ca nghiệm thu](verification.md) · [Migration](migration.md)

Mỗi mã dưới đây là một đơn vị review có thể chia thành nhiều PR nhỏ. Tất cả đang ở trạng thái **chưa triển khai**. Chỉ chuyển mốc khi có bằng chứng từ bản build tương ứng. Một thay đổi đang được xử lý trong working tree có thể đáp ứng một phần PR. Kiểm lại trước khi làm để không ghi đè công việc đã có.

## Thứ tự và phần có thể làm độc lập

```mermaid
flowchart TD
  B[00 Baseline] --> P[01 Profile]
  B --> W[02 Wire]
  W --> G[03 Gateway]
  P --> G
  W --> T[04 Transport]
  G --> D[05 Pair và xem]
  T --> D
  P --> L[06 Store]
  L --> C[07 Command]
  D --> C
  C --> S[08 Live và resume]
  S --> F[09 Personal]
  F --> H[10 Cloud nền]
  H --> I[11 Identity]
  H --> O[12 Projection và outbox]
  I --> R[13 Replica]
  O --> R
  R --> X[14 Relay và chuyển route]
  X --> M[15 Mobile và import]
  M --> Z[16 Beta]
```

Sau baseline có thể làm 01 và 02 độc lập. Khi wire ổn định, transport loopback có thể tiến song song gateway. Không để hai PR cùng thay schema SQLite hoặc đồng thời di chuyển và sửa logic doc_host. Cloud có thể chuẩn bị fixture sớm nhưng không buộc milestone Personal phụ thuộc VPS.

## Mốc A · Bản local an toàn và hợp đồng ổn định

### PR 00 — Đặt mốc đo trước khi sửa

- [ ] Chụp git revision và trạng thái thay đổi không chứa dữ liệu riêng. Kiểm manifest chính, desktop và phiên bản bindings. Ghi test nào đã lỗi sẵn.
- [ ] Tạo harness giả phát trace cố định gồm text rời, tool, approval, text dài, edit, cancel. Seed cache 100, 1.000, 10.000 entry và danh mục 1/28/56/80 chat. Không dùng prompt thật.
- [ ] Gắn trace tại queue_command, drain, provider delta đầu, segment commit, RPC send, viewer apply và paint. Ghi lý do stop_sync, watcher count, writer, focus, pending, thời gian đợi mutex opening và SQLite.
- [ ] Chạy V01–V03 trong [verification](verification.md). Lưu báo cáo baseline, cỡ mẫu, CPU và topology. Nếu không tái hiện được churn vẫn giữ baseline, không coi giả thuyết là kết luận.

### PR 01 — Tách chọn profile khỏi auth

- [ ] Đối chiếu [migration](migration.md) với trạng thái cleanup mới nhất. Thêm resolver immutable cho mỗi runtime. Mở local thật khi không có tài khoản. Tách login provider AI khỏi login Koala.
- [ ] Đưa key server/user hoặc fingerprint vào cache root. Đổi lifecycle desktop, iOS và Android trước khi thêm login mới. Xóa đường xóa core dùng chung khi đổi owner sau khi fixture chuyển đổi đã qua.
- [ ] Dừng worker theo generation, đóng handle và khóa cache cũ trước khi publish profile mới. Không tự chuyển store đang chạy vì token hết hạn.
- [ ] Chạy M01–M03, G04. Rollback bằng con trỏ profile cũ khi chưa có ghi mới. Không xóa store cũ.

### PR 02 — Hợp đồng DTO và compatibility

- [ ] Tạo crates/wire, đưa vào Cargo workspace. Khai báo envelope, lỗi, version, capability, DTO tối thiểu và fixture hai phiên bản theo [wire](spec/wire.md).
- [ ] Viết projection read-only cho fixture message, tool và draft. Test trường cấm trước khi nối mạng. Không import trực tiếp nội bộ engine trong wire.
- [ ] Kiểm thử W01–W03. Cấm merge nếu client cũ nuốt row không hiểu nhưng tăng cursor. Chưa thay runtime mặc định.

### PR 03 — Cổng mạng từ chối mặc định

- [ ] Implement principal tường minh, resolver project, bảng method → scope và adapter chuyển ý định hợp lệ thành lệnh nội bộ. Gateway chỉ nghe loopback test tới khi ghép máy xong.
- [ ] Truyền principal qua mọi async task. Rà lại các đường gọi ngầm Caller::Local. Giữ IPC cũ bằng adapter local được nhận diện rõ.
- [ ] Kiểm G01–G03, W03. Nếu lỗi, tắt listener mới và giữ local. Không mở cổng IPC ra LAN.

## Mốc B · Koala Personal

### PR 04 — Multiplex loopback

- [ ] Tạo crates/transport với framing, handshake, stream ID, priority queue, credit, timeout và generation. Dùng transport in-memory để test trước WSS thật.
- [ ] Kiểm fairness khi hai consumer đọc chậm, cancel giữa chunk và frame lớn hơn cửa sổ. Bổ sung byte counter cho buffer ráp frame.
- [ ] Chạy T01–T03. Reject queue không giới hạn. Chưa sửa cấu hình Edge cũ.

### PR 05 — Ghép host và xem một chat

- [ ] Pair QR một lần và revoke local. Hiển thị tên, fingerprint, project và quyền. Hoàn thiện LAN trước, sau đó adapter Tailscale, rồi SSH loopback desktop. Mỗi adapter có test mất mạng riêng.
- [ ] Dùng một subscription danh mục và một subscription C. UI ghi route và nguồn dữ liệu. Mở tail và trang cũ read-only, đổi tab rồi hủy observer.
- [ ] Chạy F2, A05, T04, G02. Thử một thiết bị thật. Rollback bằng disable private gateway, giữ grant trong storage riêng chờ quyết định của user.

### PR 06 — Tách persistence ở ranh giới transaction

- [ ] Đưa SQLite, migrations, backup và recovery về store theo từng nhóm. Re-export tạm để engine cũ vẫn build. Không đổi schema và rename package trong cùng commit cơ học.
- [ ] Thêm schema tăng dần cho intent, claim, generation và projection index. Test apply migration trên DB fixture có WAL và snapshot cũ. Reader cũ chỉ mở bản sao tương thích.
- [ ] Chạy M02, S01, S02. Xác định điểm commit duy nhất trước khi làm upload.

### PR 07 — Command ổn định xuyên reconnect

- [ ] Tạo ID từ client trước local intent và cả trường hợp attachment bị giữ. Thêm lookup, dedup theo principal và kiểm payload. Có adapter cấp ID cho IPC cũ.
- [ ] Bind ledger theo cùng ID, tách accepted_host và dispatching, hiển thị unknown. Rà mọi đường retry tự động sau crash. Test host mất điện tại từng điểm trong C01–C04.
- [ ] Chỉ bật quyền run sau khi read-only đã qua test. Terminal input và approval giữ cơ chế riêng, chưa bật từ xa nếu chưa có test quyền.

### PR 08 — Draft và resume foreground

- [ ] Phát overlay qua IPC và direct. Giữ commit 120 ms trong A/B. Thêm reset khi sai offset và khi message bị edit. Gắn hook paint desktop và mobile.
- [ ] Chuyển chat nền sang summary. Không khởi tạo ChatClient legacy cho mỗi virtual stream mới. Kiểm scheduler bằng T01, S03–S05, V01–V03.
- [ ] Nếu không đạt, tắt overlay riêng và giữ bản bền. Chỉ tối ưu khóa mở doc theo chat hoặc fast path diff khi trace xác định chỗ tốn thời gian.

### PR 09 — Chốt Personal trên thiết bị thật

- [ ] Regenerate binding Swift/Kotlin, kiểm App background → foreground, máy sleep/wake, uninstall/re-pair và rollback bản cập nhật.
- [ ] Test Mac host + iPhone, desktop peer, Android viewer, Linux SSH host. Ghi rõ platform chưa có thiết bị test. Thử block toàn bộ Koala/Zeron khi ghép riêng, dùng provider giả.
- [ ] Cổng mốc B gồm xem tail, chạy lệnh, reconnect, revoke và restart không mất dữ liệu. Có đường tắt gateway nhưng vẫn mở được local.

## Mốc C · Koala Cloud

### PR 10 — Một VPS thử nghiệm

- [ ] Tạo apps/cloud và infra/vps theo [operations](operations.md). Cấu hình từ môi trường, secret tách khỏi repo, health, readiness, shutdown, migration và log đã lọc.
- [ ] Tạo schema và policy theo [cloud](spec/cloud.md). Test isolation với hai user và pool một connection. Chạy B01–B03 trước khi nhận bản sao của người dùng.

### PR 11 — OAuth và quản lý thiết bị

- [ ] Google OIDC trước, GitHub sau. Tách transaction provider và code Koala. Callback mobile đã xác minh, desktop loopback. Link identity, xử lý conflict và trường hợp không có email.
- [ ] Rotate refresh, renew WSS, logout, revoke, step-up, cấp grant theo project. Ban đầu dùng IdP giả. Sau đó dùng tài khoản test trên đúng domain staging.
- [ ] Chạy A01–A04, G01–G04. Kiểm tra cặp private khi đăng nhập, đổi tài khoản và logout. Không tự đưa project cũ lên server.

### PR 12 — Xuất projection và outbox

- [ ] Theo [sync](spec/sync.md), ghi generation cùng lưu doc, dựng projection nhất quán, cấp seq, lưu batch bất biến. Thêm metric G−E, H−A, bytes và tuổi batch cũ nhất.
- [ ] Backfill có xác nhận rõ phạm vi, hỗ trợ pause và resume, chế độ hết disk. Chạy S01–S05, W03. Tắt uploader nếu lỗi nhưng không xóa batch chưa ACK.

### PR 13 — Replica, catalog và file

- [ ] Viết transaction nhận batch, receipt, account_events và checkpoint. Thử subscriber bỏ lỡ notification nhưng vẫn bắt kịp. Mở tail khi host tắt, edit trang cũ, archive và tombstone.
- [ ] Thêm file staging, xác minh trước ready và dọn file mồ côi. Thử cross-user và quota. Chạy S01–S06, B01–B04.
- [ ] Không mở upload dữ liệu thật tới khi backup test và khả năng xóa replica đã qua.

### PR 14 — Relay dự phòng và đổi đường

- [ ] Routing theo device đã xác minh. Một connection chính mỗi thiết bị, ưu tiên control. Dùng relay đang sẵn sàng trong lúc probe. Chuyển direct theo cursor và generation.
- [ ] Chạy T01–T05 và C01–C04. Tắt nâng cấp route độc lập nếu lỗi. Không cho cặp private tự đi relay.

### PR 15 — Hoàn thiện app và importer

- [ ] Màn hình login, danh sách thiết bị, xin quyền, thu hồi, route, thời điểm sync, trạng thái draft, pending, unknown và snapshot stale. Không dựa riêng vào màu sắc.
- [ ] Thử import dry run, resume và rollback với fixture từng phiên bản. Hoàn thiện M01–M05. Thêm CLI device login nếu cần Cloud trên host không browser.
- [ ] Phát hành giới hạn cho chủ VPS. Chạy F1–F7 trong [flows](flows.md), ghi lại bước chưa qua và artifact.

## Mốc D · Beta

### PR 16 — Quyết định mở rộng

- [ ] Diễn tập B01–B05, phục hồi DB, file, mất phiên, gián đoạn VPS và credential bị revoke. Chốt SLO bằng số đo thay vì dự báo.
- [ ] Xác nhận quota, chi phí egress, chính sách lưu/xóa, nội dung thông báo quyền riêng tư và cách lấy backup. Rà việc backend có thể đọc transcript. Nếu cần E2EE trước public, hoãn public để giải quyết.
- [ ] Chỉ đổi tên package và app sau một build release thử riêng có ký. Dọn route cũ theo inventory và khả năng rollback. WebRTC tự động, host handoff và mailbox mở thành đề xuất riêng.

## Mẫu bằng chứng mỗi PR

Ghi mã PR, phạm vi file, hành vi trước/sau, profile và version liên quan, ca đã chạy, kết quả, lỗi còn lại, lý do chưa chạy trên nền tảng cụ thể, cách rollback và vị trí artifact đã lọc. Khi thay wire, cập nhật fixture cả N và N−1. Khi thay schema, kèm forward migration và một bài restore. Khi thay auth hoặc grant, kèm test bị từ chối.
