# Kiến trúc và các quyết định v1

[Trang đầu](README.md) · [Luồng sản phẩm](flows.md) · [Bản đồ code](structure.md)

## Một chat chạy ở đâu?

Host là tiến trình engine có checkout và phiên provider. Một chat có đúng một host ghi. Mac có thể chạy A và xem B do PC chạy. Điện thoại chỉ là viewer. Một VPS cá nhân có thể là host thứ ba qua SSH. Dịch vụ koala-cloud chạy trên VPS không có quyền truy cập repo hay tự thực thi prompt. Máy khách không cần nối với mọi máy khác trong tài khoản.

```mermaid
flowchart LR
  subgraph H[Máy sở hữu project]
    UI[Desktop hoặc CLI] -->|IPC| E[Engine]
    E <--> A[Agent adapter]
    E --> L[(Loro và SQLite)]
    L --> P[Bộ lọc dữ liệu]
    E -->|Draft đã lọc| G[Gateway trên host]
    P --> G
    P --> O[Outbox bền]
  end
  subgraph V[Thiết bị xem]
    C[Client Rust] --> D[(Cache và cursor)]
    C --> M[Desktop hoặc mobile]
  end
  subgraph S[VPS Koala]
    W[Cloud API và WSS] --> DB[(PostgreSQL)]
    W --> F[Kho file riêng]
  end
  G <-->|Direct được duyệt| C
  G <-->|Điều khiển và relay| W
  O -->|Batch đã lọc| W
  W <-->|Lịch sử và live| C
```

Luồng direct chỉ rút ngắn đường live. Khi bật Cloud Sync, host vẫn đẩy bản đã commit tới VPS để máy mới có lịch sử. Khi tắt Cloud Sync, dừng cả upload lẫn đường relay của project. Người dùng muốn xem riêng phải ghép private và được cấp quyền riêng.

## Ai có quyền ghi?

| Dữ liệu | Nguồn chính thức | Bản sao và cách xử lý xung đột |
|---|---|---|
| Tài khoản, session, thiết bị Cloud | PostgreSQL trên VPS | Cache theo server và user. Server phát sự kiện thay đổi quyền, host kiểm tra lại khi reconnect |
| Quyền thực thi | Chủ host phê duyệt theo project, thiết bị và kênh | Quyền Cloud phải còn hiệu lực cả ở VPS và host. Private chỉ lưu tại host. Áp dụng quyền hẹp hơn |
| Định danh chat, host và project đã sync | Danh mục Cloud ghi nhận binding do host đăng ký | V1 host cố định. Máy khác không thể chiếm chat bằng seq lớn hơn |
| Lịch sử, chỉnh sửa, tool và trạng thái lượt | Host qua Loro và SQLite | Cloud nhận trạng thái hiển thị có revision. Viewer đề nghị thay đổi qua command |
| Tên hiển thị, pin, archive trong Cloud | VPS theo phiên bản metadata | Gửi expected_version. Conflict trả bản mới để người dùng xác nhận. Host không xuất đè metadata này từ snapshot cũ |
| Đã đọc, vị trí cuộn | Đã đọc theo user và chat, vị trí cuộn theo máy | Tăng read cursor theo mốc đã thấy. Không ghi vị trí cuộn mỗi frame |
| Draft đang phát | Bộ nhớ host trong lượt hiện tại | Có thể bỏ và lấy lại. Không dùng để xác nhận command |
| Repo, cwd, token, quyền chạy, output thô | Host | Không nằm trong bản đồng bộ. File người dùng đính kèm cần luồng riêng |

Tách rõ ba câu hỏi trước khi mở một luồng. Danh tính nào yêu cầu? Project cho phép gửi qua đâu? Thiết bị được làm gì? Thay đường mạng không thay đổi câu trả lời. Hai máy dùng cùng tài khoản không mặc nhiên có quyền mở terminal của nhau.

## Các quyết định và lý do

### D1. Giữ Loro ở host và lọc dữ liệu trước khi xuất

`SessionDoc::queue_command` lưu payload của lệnh Run. `RunRequest` có cwd, sandbox và auto_approve. Đẩy update nguyên bản khiến Cloud phải hiểu dữ liệu thực thi và làm khó việc giới hạn trường được chia sẻ. Chọn tạo kiểu hiển thị riêng, từ đó dựng lại được bản Cloud. Chấp nhận chi phí duy trì mapping và version. Kiểm tra bằng fixture gắn chuỗi đánh dấu vào trường cấm.

Không viết thêm một event store độc lập cạnh Loro để tái hiện toàn bộ engine. Hàng thay đổi phục vụ vận chuyển có thời hạn lưu. Xóa chúng sau checkpoint vẫn dựng lại được lịch sử hiển thị từ trạng thái chuẩn. Lệnh chạy lại có ledger riêng vì gộp trạng thái không thể đại diện cho side effect.

### D2. Một kết nối Cloud mỗi thiết bị đang hoạt động

Mỗi cặp đang tương tác có thể có thêm một phiên direct. Một subscription danh mục cung cấp summary. Chỉ chat foreground và công việc đang chuyển mới giữ hàng đợi dữ liệu. Upload file dùng HTTP độc lập. Mạng chậm vẫn gây nghẽn trên TCP, vì vậy giới hạn frame, byte đang bay, thời gian chờ và kích thước queue. Không tăng cap socket để che vòng lặp điều phối.

### D3. Hai tốc độ hiển thị và lưu trữ

Giữ nhịp commit hiện có khi thử nghiệm. Overlay văn bản phát ở nhịp nhanh hơn trên chat đang nhìn. Khi frame bền tới thì đối chiếu theo turn và revision. Dữ liệu draft được lọc như dữ liệu bền. Trễ render, trễ provider và trễ đồng bộ là ba phép đo riêng.

### D4. Một backend nhỏ, có giới hạn tin cậy công khai

Rust/Axum/Tokio, PostgreSQL, Caddy và volume riêng. Có một điểm lỗi khi VPS dừng. Gateway giữ kết nối trong RAM và phục hồi bằng DB. Backend đọc được lịch sử Cloud đã lọc và nội dung relay qua nó. TLS không làm dữ liệu trở thành E2EE. Nếu cam kết Cloud không đọc được nội dung là điều kiện phát hành, dừng phát hành tính năng Cloud để thiết kế enrollment, khôi phục và xoay khóa riêng.

### D5. Quyền xác thực và quyền chạy tách biệt

Chọn thời hạn phát hiện mất kênh Cloud hữu hạn thay vì tra VPS trên từng phím terminal. Không cho ticket cũ tự gia hạn khi mất mạng. Người dùng cần thao tác khi VPS chết có thể dùng cặp private đã cấp riêng. Xem [điều kiện thu hồi](spec/auth.md).

## Tác động tới tính năng đang làm song song

- [Agent orchestration](../agent-orchestration/README.md) tiếp tục quản lý quan hệ parent, child và assignment. Bản sync mang tham chiếu ID khi cả hai phía được xem. Không suy ra quyền đọc child từ parent. Không triển khai teleport trong thay đổi này.
- [Message edit](../message-edit/README.md) cần revision mới và vô hiệu hóa trang cũ khi chỉnh lịch sử. Không coi mọi thay đổi là nối đuôi. Hợp đồng ở [sync](spec/sync.md).
- [Usage](../usage/README.md) không được xuất nguyên provider response qua Cloud. Chỉ thêm trường tổng hợp khi đã chốt phạm vi hiển thị và kiểm thử lọc dữ liệu.

## Bằng chứng và giới hạn

[Phân tích log](../../../docs/research/relay-sync-latency-vi.md) ghi nhận một đợt 10.027 lần caught up trên 80 chat trong 3 giờ. 28 slot và quantum 30 giây tương thích với nhịp quan sát. Chưa ghi được lý do dừng từng slot của binary khi đó. Phải kiểm tra cả khóa mở doc, diff transcript, journal mobile và sự cố mạng. Không dùng số này làm benchmark cho Koala.

Đọc thêm [thiết kế trước review](../../../docs/research/koala-cloud-mesh-vi.md) và [cấu trúc dự kiến](../../../docs/research/koala-project-structure-vi.md). Trong repo tham chiếu, xem T3 Code `ThreadStream.ts` về resume, Zoes `internal/agent/agent.go` về draft và bb `apps/host-daemon/src/stream-send-window.ts` về giới hạn byte. Đây là tham khảo thiết kế, không phải dependency build.
