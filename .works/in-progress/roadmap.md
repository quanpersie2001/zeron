# Roadmap chung · Các công việc đang triển khai

Cập nhật 01/01/2027 · Bản đề xuất điều phối bốn hướng trong `.works/in-progress/`. Thứ tự dưới đây dựa trên phụ thuộc kỹ thuật và rủi ro dữ liệu. Chưa gán người thực hiện hoặc ngày phát hành. Mỗi kế hoạch con giữ chi tiết nhiệm vụ và test của mình.

**Mục tiêu gần nhất** là người dùng tiếp tục công việc trên một máy sau restart mà không mất tin, giao nhầm kết quả hay chạy lặp. Song song, xây đường xem chat từ máy thứ hai và trang Usage local. Khi đã kiểm chứng quyền và biên nhận gửi, mở điều khiển từ xa. Sau cùng mới đưa dữ liệu thật lên VPS.

## Bắt đầu từ đâu?

| Hướng | Phần đã biết khi lập roadmap | Việc kế tiếp có thể nhận ngay | Kết quả đầu tiên đáng phát hành |
|---|---|---|---|
| [Agent Orchestration](agent-orchestration/roadmap.md) | [Side chat và Branch](../done/side-chat-branch.md) đã có ở #22. [Glossary #25](../done/glossary.md) và [Take over #26](../done/take-over.md) đã merge | Đối chiếu test hiện có và tái hiện [5 rủi ro recovery](agent-orchestration/delegation/recovery.md) | Child hoàn tất được báo đúng parent sau đổi chủ và restart |
| [Message Edit](message-edit/plan.md) | Thiết kế A/B, chưa có nghiệm thu sửa tin. Mobile để sau | A1 bật checkpoint lượt hoàn tất, A2 hợp nhất tìm phiên. Chốt A5 cùng Koala | Nền phiên dùng lại cho Side chat và Branch, sau đó sửa từ một tin trên desktop |
| [Usage](usage/plan.md) | Thiết kế P0–P5, chưa có nghiệm thu MVP | T0.1 → T0.2 → T0.3. Chuẩn bị fixture không chứa hội thoại | Cost, Tokens và Limits trên desktop cho Claude Code, Codex, Pi |
| [Koala](koala/roadmap.md) | [Thiết kế K0–K6](koala/README.md) và [PR 00–16](koala/plan.md), chưa nghiệm thu | K0 đo trước thay đổi, sau đó PR 01 profile và PR 02 wire | Personal qua LAN, Tailscale hoặc SSH, không cần Koala Cloud |

Ký hiệu **R** là đợt phối hợp, **K** là mốc Koala. A1, B3 thuộc Message Edit. P và T0.x–T5.x thuộc Usage. TP là Teleport. Mã test như T01 chỉ có nghĩa trong [ma trận Koala](koala/verification.md). Không coi một file, tên RPC hay nhánh đã merge là bằng chứng một mốc đã chạy trên bản hiện tại.

## Bản đồ các đợt

| Đợt | Agent Orchestration | Message Edit | Usage | Koala |
|---|---|---|---|---|
| R0 · Chốt hiện trạng | Đợt 0 đã xong. Kiểm tra độ phủ test recovery | A1 và thiết kế test khôi phục | P0 tuần tự | K0 baseline trước sửa scheduler |
| R1 · Nền local | Đợt 1, regression recovery, dựng bộ đo đợt 2 | A2 → A3, A1 + A3 → A4, hợp đồng A5 | P1 và P2 độc lập | K1 profile, DTO, quyền. Mux loopback |
| R2 · Các bản đầu dùng được | Hoàn thiện đợt 2, reader tương thích đợt 3 | A5, B1/B2/B3 rồi B4–B6 | Chốt MVP P0 + P1 + P2, loại T2.7 | K2 xem riêng, PR 06 store, PR 07 command |
| R3 · Personal | Đợt 3 queue, tool và tìm tiêu đề. Thử hai máy có đích rõ | B5 kiểm viewer cũ và reconnect, regression B6 | P3 theo nhu cầu, ưu tiên gắn session và chống đếm trùng | K3 live, resume và thiết bị thật |
| R4 · Cloud giới hạn | Đợt 4 tìm nội dung theo quyền. Đo Task độc lập | Kiểm lịch sử rút ngắn trên replica | Chỉ thử gộp máy với phạm vi được phép | K4 VPS, OAuth, replica → K5 relay và import |
| R5 · Quyết định phát hành | Đợt 5 nếu có bằng chứng, đợt 6 rà chuỗi còn lại | Chốt ma trận provider và client tương thích | Đánh giá P4 plugin, P5 mobile riêng | K6 restore, bảo mật, tải và rollback |

Các hàng là thời điểm nên **phối hợp**. Không cần đợi cả hàng xong để phát hành một tính năng độc lập. Nếu chỉ làm một hướng, dùng cột tương ứng và kiểm các điều kiện giao nhau bên dưới. Ví dụ Usage MVP không phụ thuộc vào VPS, Teleport hoặc Edit.

## Phụ thuộc thật giữa các hướng

```mermaid
flowchart TD
  CP[Edit A1 · Checkpoint] --> FORK[Edit A4 · Fork phiên]
  GEN[Edit A2 → A3 · Thế hệ phiên] --> FORK
  GEN --> CUT[Edit B3 · Cắt lịch sử]
  ACK[Biên nhận A5 và hợp đồng gửi] --> CUT
  ACK --> SEND[Koala 07 · Gửi từ xa]
  AUTH[Koala 03 · Quyền] --> VIEW[K2 · Xem riêng]
  VIEW --> SEND
  SEND --> P[K3 · Personal]
  CUT --> TEST[Thử cắt lịch sử khi viewer offline]
  P --> TEST
  P --> CLOUD[K4–K5 · Cloud]
  CLOUD --> BETA[K6 · Quyết định beta]
  REC[Recovery giao việc] --> TWO[Thử thực thi hai máy]
  AUTH --> TWO
  U0[Usage P0] --> U1[Usage P1 · Token và chi phí]
  U0 --> U2[Usage P2 · Hạn mức]
  U1 --> UM[Usage MVP]
  U2 --> UM
```

Mũi tên chỉ phụ thuộc của kết quả hoặc bài thử đích. A1 cần cho A4. A3 và A5 cần cho B3. Xem các nhánh còn lại trong [plan Edit](message-edit/plan.md). Thử tích hợp Edit và Personal cần cả hai tính năng, nhưng mỗi bên vẫn có thể triển khai với fixture của bên kia.

## Việc có thể bắt đầu trong vòng đầu

| Luồng | Đầu ra cần review | Điểm dừng để ghép |
|---|---|---|
| Độ tin cậy của giao việc | Kiểm tra follow-up, mất ACK, approval, tạo chat rồi gửi lỗi và chọn provider. Viết regression cho phần còn thiếu | Trước khi đổi ACK hoặc cách giao kết quả, rà hợp đồng gửi và ID với Edit |
| Phiên và lịch sử | Test A1 trên bốn provider và truy vết mọi nguồn resume cho A2. Lưu fixture lượt thành công, dừng, lỗi, subagent | Trước khi đổi cách ghi journal hoặc commit, ghép với kế hoạch PR 06 và A5 |
| Usage local | T0.1 định nghĩa token, T0.2 store và dedupe, T0.3 fixture đã lọc. Mỗi bước có test riêng | Thống nhất tên type và phạm vi quyền trước khi thêm RPC đọc Usage |
| Kết nối Koala | K0 trace từ gửi tới paint và lý do dừng slot. Sau baseline tách profile và DTO | Chốt command_id, thời điểm nhận bền và quy tắc cache trước khi bật quyền chạy |

Nếu chỉ có một người thực hiện, đề xuất chạy baseline trước, bật A1 sớm để các lượt mới có checkpoint, xử lý lỗi recovery tái hiện được, rồi triển khai nền profile, session và quyền. Có thể xen Usage P0 khi chờ thử provider thật. Ưu tiên không thay cùng lúc scheduler, đường gửi và persistence trong một PR.

## Năm hợp đồng phải thống nhất

### 1. Ai chịu trách nhiệm khi người dùng nhấn gửi?

[Edit A5](message-edit/plan.md) xác định biên nhận trong engine. [Koala PR 07](koala/plan.md) đưa biên nhận đó ra client. [Delivery](agent-orchestration/delegation/delivery.md) xác nhận giao kết quả giữa các chat. Ba sự kiện khác nhau. Chốt một command_id trước lần gửi đầu và một nơi trong engine quyết định dispatch. Assignment giữ ID và biên nhận kết quả riêng, có quan hệ tới command khi cần truy vết.

**Kiểm tra chung.** Mất ACK sau khi ghi bền, reconnect rồi hỏi lại. Lệnh đã nhận nhưng chắc chắn chưa giao có thể tiếp tục. Khi provider có thể đã nhận, chuyển sang trạng thái cần xác minh, không tự chạy lại. Khi child đã hoàn tất nhưng parent chưa ACK, giao lại kết quả theo đúng ID, không chạy lại child.

### 2. Phiên provider, lịch sử và cursor là các mốc khác nhau

[Provider session](agent-orchestration/chat/provider-session.md) quyết định ngữ cảnh mà agent được phép dùng. Edit tăng history.generation khi cắt. [Sync Koala](koala/spec/sync.md) dùng seq để vận chuyển và revision để thay đổi message. Checkpoint của provider dùng để fork phiên. Snapshot Cloud dùng để xem lại. Không suy ra một trong các mốc này từ mốc khác.

**Kiểm tra chung.** Máy V offline ở bản cũ, M sửa một tin ở giữa rồi chạy lại. V nối lại, bỏ phần bị cắt và overlay cũ, giữ bản người dùng đang soạn để xem xét. Child thuộc đoạn bị cắt không được đánh thức parent. Agent không nối lại phiên chứa nội dung đã bỏ. Giá trị đã tính từ log Usage vẫn phản ánh tài nguyên thật đã dùng.

### 3. Quyền tác nhân và quyền thiết bị

Kiểm tra [recovery và approval](agent-orchestration/delegation/recovery.md) cùng [gateway Koala](koala/spec/auth.md). Principal local, agent, peer private và thiết bị Cloud phải được phân biệt ngay tại cổng nhận. Không sử dụng tên nút hoặc locale để quyết định loại quyền. Mất task context phải từ chối thao tác mạng.

**Kiểm tra chung.** Agent không tự trả lời approval nhạy cảm. Thiết bị chỉ xem không thể run, takeover, sửa tin hay đọc file. Đổi route không mở rộng grant. Thu hồi trên host ngắt quyền trước lần dispatch kế tiếp.

### 4. Dữ liệu Usage đi tới đâu?

[Usage](usage/README.md) đọc log provider sau khi người dùng cấp quyền. P1/P2 hoạt động local. Việc hỗ trợ RPC từ máy khác phải có scope riêng và kiểm tra nguồn. Không tự xuất log, token, đường dẫn, chi phí hay hạn mức vào Cloud Sync. T3.9 chỉ bật khi đã có quy tắc gộp và quyền truy cập giữa máy.

**Kiểm tra chung.** Quét lại cùng log không tăng tổng. Hai máy cùng quan sát một nguồn không đếm đôi. Sửa hoặc xóa chat không làm mất chi phí đã phát sinh. Đổi account không hiển thị nhầm tên project hay chi phí. Kiểm cold open khi scanner chạy nền để không phá ngân sách Koala.

### 5. Chuyển kết nối, chuyển parent và chuyển host

[Take over](agent-orchestration/delegation/takeover.md) thay parent nhận kết quả. [Handoff route](koala/spec/transport.md) đổi đường qua mạng tới cùng host. [Teleport](agent-orchestration/teleport.md) chuyển quyền chạy sang máy khác. V1 Koala chốt một host ghi cố định. TP0 có thể làm bằng hai engine giả lập ngay khi rõ điểm ghi bền. TP1 dùng cùng commit và provider, TP2 thêm code dở, TP3 mới thử việc đang chạy.

**Kiểm tra chung.** Tắt máy nguồn sau chuyển quyền đã xác nhận, khởi động lại với ACK cũ và bảo đảm không có hai writer. Cho tới khi chứng minh được, không bật Teleport trong sản phẩm Cloud. Thử nghiệm này không chặn Personal hay Usage.

## Nơi dễ xung đột khi chia việc

| Vùng thay đổi | Cách ghép đề xuất |
|---|---|
| sessions.rs, doc_host.rs, journal | Chốt fixture restart và A5 trước. Tách PR cơ học đổi module khỏi PR đổi hành vi. Rebase và chạy lại Edit + command + delivery trước khi ghép |
| RPC, proto, MCP và wire | Khai báo contract và capability trước. Mỗi work có test thiếu quyền và client cũ. Chỉ DTO đã duyệt ra mạng |
| Desktop sidebar, chat, Settings | Giữ route Usage, editor và Mesh riêng. Một lượt kiểm tra chung phím tắt, bản dịch, trạng thái rỗng và offline |
| Store, profile, cache mobile | Một thứ tự migration rõ ràng cho mỗi DB. Không để cleanup tài khoản xóa store khác. Không đưa reader Usage vào transaction ghi transcript |
| Đo hiệu năng | Dùng chung bộ phát provider giả. Chạy riêng từng tính năng rồi bật cùng lúc. Báo số liệu theo build và nền tảng |

## Điều kiện công bố mỗi phần

| Bản có thể phát hành | Điều kiện tối thiểu | Khi cần thu hẹp |
|---|---|---|
| Orchestration local | Take over đúng parent, có kết quả tái hiện năm rủi ro và regression cho lỗi đã xác nhận, restart không mất kết quả | Tắt tool mới, giữ reader cũ và dữ liệu |
| Edit desktop | A1–A5 và B1–B6 đạt. Thử Claude, Codex, Pi, OpenCode. Cắt tin giữa, đồng thời và restart không làm lộ lịch sử cũ | Tắt capability Edit, không rollback lịch sử đã cắt |
| Usage MVP | P0 + P1 + P2 trừ T2.7. Fixture đúng số token, scan lặp không đổi, quyền nguồn và limits đúng, qua ngân sách spec | Tắt nguồn chưa đạt và hiển thị phạm vi thiếu. P3–P5 tách riêng |
| Koala Personal | K3 qua thiết bị thật, private dùng được khi chặn Cloud, không cấp quyền ngoài grant | Giữ xem riêng hoặc local theo phạm vi đã qua |
| Koala Cloud beta | K4–K6, hai user cách ly, khôi phục backup, đổi route và import đã thử. Khi Edit được bật, phải qua bài rút ngắn lịch sử trên replica | Khóa enrollment, upload hoặc relay riêng. Giữ local và private |

Task/WorkLedger chạy theo [thử nghiệm riêng](agent-orchestration/task-workledger/README.md). Chỉ lên sản phẩm khi có bằng chứng cải thiện việc khôi phục context. Auto Placement, Board, Teleport nâng cao, plugin và mobile Usage không tự đi vào phạm vi beta của Koala.

## Cập nhật sau mỗi đợt

Ghi tại roadmap của work tương ứng hoặc plan nếu chưa có roadmap riêng. Mỗi lần thay trạng thái cần commit/PR, nền tảng, bài thử, bằng chứng, rủi ro còn lại và quyết định tiếp theo. Cập nhật bảng đầu trang này khi có mốc phát hành hoặc phụ thuộc mới. Khi kết thúc toàn bộ phạm vi một work, chuyển tài liệu tổng kết sang [done](../done/) và sửa các link liên quan. Không đánh dấu xong một work chỉ vì đã có thiết kế.
