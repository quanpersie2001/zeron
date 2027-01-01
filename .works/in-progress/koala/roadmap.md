# Roadmap Koala · Từ máy cá nhân đến Cloud beta

[Roadmap chung](../roadmap.md) · [Tổng quan Koala](README.md) · [Kế hoạch 17 PR](plan.md) · [40 ca kiểm chứng](verification.md)

Cập nhật 01/01/2027 · Đề xuất thứ tự bàn giao · Chưa có mốc triển khai nào được nghiệm thu. Các số PR bên dưới là mã trong kế hoạch, không phải số pull request trên GitHub.

**Ưu tiên đầu tiên là dùng Koala giữa hai máy khi VPS bị chặn.** Sau khi kiểm chứng được điều đó, bổ sung đăng nhập và lịch sử Cloud. Người dùng có thể dừng ở Personal mà vẫn có một sản phẩm hữu ích.

## Bản đồ bàn giao

| Mốc | Người dùng có thể làm gì sau mốc này? | Phạm vi | Bằng chứng để chuyển bước |
|---|---|---|---|
| K0 · Đo hiện trạng | Tái hiện chat chậm với cùng dữ liệu trước và sau thay đổi | A · PR 00 | Trace tách được provider, chờ slot, import, diff và paint |
| K1 · Local độc lập | Mở chat cũ, đổi tài khoản và chạy agent không cần Koala Cloud | A · PR 01–03 | Profile tách biệt, gateway từ chối khi thiếu quyền |
| K2 · Xem qua kết nối riêng | Ghép điện thoại, xem lịch sử và live trên host đã chọn | B · PR 04–05 | Hai thiết bị thật, thao tác thu hồi có hiệu lực, không gọi Cloud |
| K3 · Personal | Gửi prompt, xem chữ và reconnect an toàn qua LAN, Tailscale hoặc SSH | B · PR 06–09 | Mất ACK không chạy lặp, số socket không tăng theo số chat nền |
| K4 · Tài khoản và bản sao | Đăng nhập trên máy mới và đọc lịch sử đã lưu khi host ngủ | C · PR 10–13 | Hai tài khoản cách ly, backup khôi phục được, watermark đúng |
| K5 · Cloud giới hạn | Tiếp tục xem khi đổi mạng, nhập project được chọn và quản lý quyền | C · PR 14–15 | Đổi đường 100 lần, chạy lại importer an toàn, rollback có bằng chứng |
| K6 · Quyết định beta | Mở đăng ký theo phạm vi tải và nền tảng đã kiểm chứng | D · PR 16 | Báo cáo tải, diễn tập sự cố, quyền riêng tư và quyết định phát hành |

Mốc là thời điểm có thể **trình diễn** kết quả. Một số PR được phép bắt đầu sớm hơn mốc liền trước. Chi tiết từng đầu việc, file và phụ thuộc ở [plan](plan.md).

```mermaid
flowchart LR
  A[K0 · Đo] --> B[01 · Profile]
  A --> C[02 · Wire]
  B --> D[03 · Gateway]
  C --> D
  C --> E[04 · Mux]
  D --> F[K2 · Xem riêng]
  E --> F
  B --> G[06 · Store]
  F --> H[07–09 · Personal]
  G --> H
  H --> I[10 · VPS]
  I --> J[11 · OAuth]
  I --> L[12 · Outbox]
  J --> M[13 · Bản sao]
  L --> M
  M --> N[14–15 · Relay và import]
  N --> O[16 · Beta]
```

## Đợt khởi động

**Làm ngay** cùng một fixture, cùng phiên bản engine và cùng cấu hình model giả. Lưu dấu mốc trước khi đổi scheduler. Tách thời gian từ lúc gửi đến provider nhận, từ delta đầu tới lần vẽ đầu, và từ reconnect tới khi viewer bắt kịp. Đếm cả timeout. Chạy [V01–V03](verification.md) với 1, 28, 56 và 80 chat. Tách tình huống chỉ có sidebar khỏi tình huống nhiều writer đang chạy.

**Sau khi có baseline**, mở hai hướng độc lập. Một hướng xử lý profile và cache mobile. Hướng kia chốt DTO, fixture tương thích và cơ chế từ chối payload sai. Hai hướng gặp nhau ở gateway. Có thể thử mux loopback ngay sau wire và thử store sau khi cố định đường dẫn profile. Chưa cần tài khoản OAuth hoặc VPS.

**Lát cắt đầu tiên nên demo** là một điện thoại chỉ được xem đúng một chat giả trên Mac. Chặn toàn bộ endpoint Zeron và Koala, ghép QR, mở tail, nhận cập nhật đã commit rồi thu hồi quyền giữa phiên. Không mở terminal hoặc quyền chạy agent để rút ngắn bài demo.

## K0–K1 · Bảo toàn local trước khi mở mạng

- Giữ một bản dữ liệu thử của local, tài khoản U, tài khoản U2 và cặp private. Khi app đổi owner, chỉ profile được chọn thay đổi. Nếu dữ liệu cũ chưa đọc được, dừng migration ở dry run.
- Ghi rõ entrypoint nào còn gắn WorkOS, org cũ hoặc Edge ở revision triển khai. Runtime mới mở local với zero credential. Không giả lập tài khoản phát triển. Đăng nhập provider AI tiếp tục theo cấu hình riêng.
- Lập danh sách method cho gateway với scope tương ứng. Thử thiếu principal trong task con, quyền xem gọi lệnh chạy, sai root và DTO chứa trường cấm. Chỉ cho ghép mạng sau khi qua gateway.
- **Nếu chưa đạt**, giữ IPC và profile gốc. Không dùng listener IPC có sẵn để thay gateway. Kết quả mong đợi ở [M01–M03, W01–W03, G01–G04](verification.md).

## K2–K3 · Personal dùng hàng ngày

| Bước thử | Cách chứng minh | Có thể lùi về đâu? |
|---|---|---|
| 04–05 · Đọc | Mở cùng C ở hai cửa sổ, đóng một cửa sổ, viewer còn lại vẫn nhận update. Thử QR hết hạn và fingerprint sai | Tắt gateway mới, giữ local |
| 06–07 · Gửi | Gửi K, ngắt ngay sau khi host nhận, nối lại và hỏi trạng thái. Quan sát số lần provider giả thực sự được gọi | Tắt quyền run, giữ xem qua private |
| 08 · Streaming | So overlay 33/50 ms với commit 120 ms trên cùng trace. Thử Unicode, sửa lịch sử, cancel, mất một frame | Tắt riêng overlay, tiếp tục gửi bản bền |
| 09 · Thiết bị thật | LAN và Tailscale trên mobile, SSH qua desktop tới Linux. Sleep/wake, đổi địa chỉ, revoke rồi khởi động lại | Giới hạn bản thử ở route và nền tảng đã đạt |

Đối chiếu [luồng F2, F4 và F5](flows.md) cùng [T01–T04, C01–C04, S01–S05](verification.md). Ở Personal, dùng direct và bộ giả lập khi ca cần Cloud. Chạy lại trên VPS thực ở K4–K5. Test giả lập không chứng nhận hành vi Cloud.

**Điểm gặp các work khác.** Trước PR 07, đối chiếu biên nhận Message Edit A5 và vòng đời assignment. Chốt một ID cho mỗi ý định, một nơi quyết định dispatch và trạng thái unknown khi không chứng minh được kết quả. Trước PR 08, dùng fixture cắt lịch sử của B5 để kiểm overlay cũ không hồi sinh. Có thể dùng fixture ngay cả khi tính năng Edit chưa phát hành.

**Điểm dừng hợp lệ.** Nếu mục đích cá nhân đã đạt ở K3, có thể phát hành bản Personal, tiếp tục đo hiệu năng và dời chi phí vận hành VPS. Không bắt người dùng ghép lại qua Cloud sau khi có bản mới.

## K4 · Máy mới xem được khi host ngủ

PR 10 dựng staging cô lập. Sau đó chạy song song PR 11 về Google/GitHub và PR 12 về projection + outbox. PR 13 ghép hai nhánh với transaction nhận batch, lịch sử và file. Xem [auth](spec/auth.md), [backend](spec/cloud.md) và [sync](spec/sync.md).

1. Tạo hai tài khoản thử, project trùng tên. U bật sync cho một project sau khi xem trước dữ liệu. Project còn lại ở local.
2. Cắt kết nối sau khi VPS commit nhưng trước ACK. Gửi lại cùng batch, kiểm seq không tăng lần hai và lịch sử không bị lặp.
3. Tắt host, đăng nhập U từ thiết bị trắng cache. Mở đúng nội dung tới mốc đã lưu, tải file có quyền và giữ prompt mới dưới dạng draft. U2 không đọc được metadata hay file.
4. Tắt sync đúng lúc finalize baseline. Xác minh batch của binding cũ bị từ chối. Khôi phục backup staging trước khi mở upload dữ liệu thật.

Nếu chưa đạt, dừng enrollment hoặc upload tương ứng. Giữ outbox và bản local. Không dùng Cloud làm nguồn ghi chính để chữa sai lệch. Các ca trọng tâm gồm A01–A04, S01–S06 và B01–B05.

## K5–K6 · Từ nhóm thử giới hạn tới beta

**K5.** Demo trọn [F1–F7](flows.md). Vừa nhận draft vừa đổi Wi-Fi sang mạng di động. Khi direct rớt, thiết bị có grant Cloud hợp lệ resume qua relay. Với grant private, mất đường riêng thì báo offline. Thử 100 vòng với lệnh đang gửi và đối chiếu số lần thực thi. Diễn tập [migration](migration.md) cả trước và sau khi phát sinh ghi mới.

**K6.** Dùng [runbook](operations.md) khôi phục từ backup cũ hơn cursor host, kiểm grant đã thu hồi không sống lại. Ghi chi phí egress, dung lượng thực, số kết nối, p95 và lỗi theo route. Nêu rõ nền tảng nào đã test trên máy thật. Nếu có rò dữ liệu, chạy trùng, mất cache ngoài phạm vi hoặc ACK trước commit thì dừng mở rộng. Nếu quá ngân sách hiệu năng, thu hẹp tải cho phép và đo lại.

## Sau v1 và điều kiện xem xét

| Hướng | Chỉ xem xét khi |
|---|---|
| WebRTC xuyên NAT | Relay chiếm tỷ lệ và chi phí đáng kể, có số liệu RTT theo tuyến và thử nghiệm chuyển đường |
| Đổi host hay Teleport | Có giao thức bàn giao quyền ghi, khóa host cũ qua restart và thử mất ACK. Xem [TP0–TP3](../agent-orchestration/roadmap.md#teleport) |
| Hàng đợi lệnh Cloud | Có nhu cầu gửi khi host ngủ, thiết kế expiry, cancel, quyền, dedup và cách xử lý lịch sử đã thay đổi |
| E2EE lịch sử | Chốt yêu cầu về niềm tin vào VPS và phục hồi khóa. Nếu đây là cam kết bắt buộc thì giải quyết trước K6 |
| Nhiều gateway | Đã đo giới hạn một process, có phương án định tuyến theo device và phục hồi khi mất thông báo |

## Cập nhật mốc

Khi có kết quả, ghi commit hoặc PR, nền tảng, ca đã chạy, số đo và đường dẫn artifact cạnh mốc tương ứng. Không suy ra hoàn thành từ sự tồn tại của module. Đồng bộ trạng thái phát hành ở [roadmap chung](../roadmap.md). Không gán ngày khi chưa biết năng lực triển khai và lịch có thiết bị thật.
