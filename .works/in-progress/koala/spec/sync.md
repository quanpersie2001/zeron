# Sync · Từ document local đến bản sao có thể phục hồi

[Trang đầu](../README.md) · [Wire](wire.md) · [Cloud transaction](cloud.md) · [Crash tests](../verification.md)

## 1. Bất biến và cursor

Một writer cho mỗi chat. Giao vận có thể lặp. Side effect ra provider không có bảo đảm exactly-once khi crash. Mục tiêu là xác định được trạng thái, không âm thầm chạy lại. Mọi bản ghi có khóa nguồn đầy đủ. Khi binding, tài khoản hoặc đời host khác nhau thì các số thứ tự không so sánh được.

| Ký hiệu | Nơi lưu | Nghĩa |
|---|---|---|
| G | SQLite nguồn | Thế hệ doc bền mới nhất |
| E | SQLite nguồn | Thế hệ doc đã dựng thành projection |
| H | SQLite outbox | Seq cuối đã cấp cho row hiển thị, kể cả chưa upload |
| S | PostgreSQL | Seq liên tục cao nhất VPS đã commit |
| A | SQLite nguồn | Mốc S host đã nhận ACK và ghi lại |
| V | Cache viewer theo binding | Seq liên tục đã apply cùng cache |
| F | PostgreSQL | Seq sớm nhất còn replay được trong chat_rows |

Trong cùng binding vận hành bình thường, E ≤ G và A ≤ S ≤ H. V có thể lớn hơn S do direct. Draft không tăng V. F có thể bằng S + 1 nếu đã dọn sạch row và có checkpoint tại S. Nếu VPS phục hồi từ backup cũ làm S thấp hơn A, đóng upload bình thường và chạy [quy trình restore](../operations.md). Không bỏ dữ liệu đúng ở host để khớp replica cũ.

Danh mục có account_seq riêng cấp trong transaction theo tài khoản. Thay đổi một chat không buộc viewer tải transcript ngay. Thay snapshot local có thể [xóa các delta cũ](../../../../crates/sync/src/store.rs#L1177). Vì thế ordinal của SQLite, Loro version vector, orderSum, số token và thời gian máy đều không thể thay các cursor trên.

## 2. Projection và ranh giới dữ liệu

| Kiểu | Cho phép | Loại trừ hoặc thay bằng tham chiếu |
|---|---|---|
| ProjectSummary | ID, tên, màu, host ID, trạng thái, version | root tuyệt đối, remote URL chứa credential, biến môi trường |
| ChatSummary | ID, tên, trạng thái, last activity, liên hệ chat cùng phạm vi | cwd, provider session ID, resume token, raw settings |
| Message | ID, vai trò, thứ tự logic, revision, text hiển thị, turn, file ID | system prompt nội bộ, payload lệnh, reasoning ẩn, thông tin xác thực |
| ToolSummary | ID, tên đã chuẩn hóa, trạng thái, thời lượng, nhãn cho phép | stdout, stderr, raw JSON, patch, arguments và đường dẫn máy |
| Draft | turn, message, revision, offset, text được phép | log, reasoning ẩn và mọi cấu trúc nội bộ khác |

Dựng DTO từ danh sách trường cho phép. Không serialize doc rồi xóa vài khóa. Dùng chung quy tắc cho tail, live, replay, attachment metadata, search và notification. Trường mới mặc định không xuất. Nếu văn bản cần lọc theo ngữ cảnh thì giữ lại phần chưa đủ ngữ cảnh thay vì phát trước rồi sửa. Không hứa phát hiện mọi bí mật trong text do người dùng hoặc AI tạo.

## 3. Ghi bền và outbox

Một batch đã cấp seq là bất biến. Có thể gộp nhiều lần đổi trước khi cấp seq, ví dụ các prefix đang stream. Không bỏ các yêu cầu tương tác chưa giải quyết, trạng thái kết thúc, xóa và sự kiện an toàn. Chúng có lưu trữ nghiệp vụ riêng và được dựng lại trong snapshot khi cần.

```text
T1 — lưu doc tại host
  BEGIN SQLite
    ghi delta hoặc snapshot theo cơ chế hiện có
    nếu export đang bật, tăng G cho đúng binding trong cùng DB
  COMMIT
  đánh thức worker sau commit

Worker — một writer theo chat
  đọc bản bền nhất quán tại g và projection trước đó
  dựng changes bằng ID, revision và tombstone ngoài transaction ghi
  BEGIN SQLite
    kiểm tra binding còn bật và E vẫn là mốc worker đã đọc
    nếu mốc sai, bỏ kết quả và đọc lại
    cấp dãy seq từ H+1, đóng batch và lưu bytes vào outbox
    cập nhật projection index, H và E=g
  COMMIT
  nếu G > E thì lên lịch vòng tiếp
  nếu không có changes vẫn tiến E, không tạo seq rỗng

Uploader
  lấy batch đầu chưa ACK, gửi nguyên bytes và batch_id
  khi nhận ACK xác thực, kiểm tra binding và biên batch
  BEGIN SQLite
    tăng A tới mốc đã xác nhận liên tục và không vượt H
    dọn batch đã phủ, giữ index phục vụ diff và phục hồi
  COMMIT
```

Nếu doc và outbox khác DB, T1 đặt dirty marker tại DB chứa doc. Ghi outbox và E cùng transaction trong DB đích, đánh dấu đã xử lý phía nguồn sau cùng dựa vào g. Crash giữa hai DB được phục hồi bằng quét G và E cùng khóa binding. Không giả định hai connection SQLite có commit chung. Không xóa marker nguồn khi còn thế hệ cao hơn.

Khi offline lâu, batch chưa ACK có thể chiếm dung lượng. Tới ngưỡng thì tạm ngừng cấp seq mới, giữ G tăng trong DB nguồn và thông báo pending. Gửi các batch đã đóng trước, sau đó dựng phần còn thiếu từ doc. Nếu storage thiếu chỗ để ghi bản local, trả lỗi lưu thật, không báo command đã nhận. Việc compact outbox bằng thay baseline cần giao thức reset rõ ràng, nằm ngoài MVP.

## 4. Nhận, bắt kịp và phân trang

1. Viewer mở cache và hiển thị ngay cùng nhãn stale nếu chưa xác minh. Subscribe sau V. Server chụp S và đăng ký theo dõi thay đổi mới mà không tạo khoảng trống. Có thể subscribe trước rồi đọc DB đến S, bỏ thông báo ≤ S và truy vấn lại phần sau S. Thông báo mất thì đối soát watermark định kỳ.
2. Nếu F−1 ≤ V ≤ S và phần thiếu trong ngân sách wire, replay row theo thứ tự. Row ≤ V bỏ qua khi trùng, cùng ID khác nội dung là lỗi nhất quán. Row > V+1 yêu cầu replay phần thiếu, không tiến V vượt gap.
3. Nếu V < F−1 hoặc quá budget, tải snapshot tail tối đa 100 item tại mốc S0, có token trang cũ gắn binding, chat và generation. Đặt lại phạm vi cache được biết, không giả định tail chứa toàn bộ lịch sử. Chuyển qua snapshot mới nguyên tử rồi replay sau S0. Nếu snapshot đang tải mà hết hạn, bỏ vùng tạm. Không bỏ UI đang có trước khi bản mới hợp lệ.
4. Nếu V > S do direct, hỏi host và đợi Cloud bắt kịp, không reset về S. Nếu đã xác minh server restore, dùng recovery generation mới. Khi nhận tombstone có thẩm quyền cho binding đã tắt, dừng cả replay đang chạy.
5. Mỗi transaction phía nhận ghi cả thay đổi và V. Page cũ tải theo thứ tự ổn định (order_key, message_id), không dùng OFFSET. Trang phải có version. Edit, delete, reorder làm stale trang liên quan và hủy response cũ theo generation. Xóa chat phát tombstone có revision cao hơn, giữ bằng chứng xóa cho đến khi tất cả cursor quá cũ bị buộc snapshot.
6. Nếu draft hoặc tail 100 item thực tế vượt giới hạn frame, chia nhỏ theo byte, cấp snapshot qua HTTP của cùng nguồn đã xác thực hoặc chuyển tham chiếu phần lớn. Không tự đưa file private lên URL công khai.

### Ví dụ phục hồi cụ thể

Trước crash, G=31, E=30, H=48, S=48, A=45, V=47. VPS đã ghi batch 46–48, ACK mất. Khi khởi động, worker gửi lại cùng batch. VPS kiểm ID và nội dung rồi ACK 48 mà không tạo row 49. Viewer nhận lại 46 và 47 thì bỏ qua, apply 48 và ghi V=48. Worker dựng g=31. Nếu có một thay đổi mới thì cấp 49. Nếu chỉ thay trường nội bộ thì E=31 nhưng H vẫn 48. Kết quả đúng không phụ thuộc số lần khởi động lại.

## 5. Draft và lượt đang stream

Bộ đệm theo turn_id và message_id giữ base_revision, draft_revision, offset byte và prefix đã xác nhận. Token đầu có thể phát ngay. Khi liên tục, thử 33–50 ms mỗi lượt xả, vẫn giữ [commit local](../../../../crates/doc/src/constants.rs#L5) 120 ms trong thử nghiệm ban đầu. Không dùng timer draft để ra quyết định approval hay tool execution.

- Offset khớp, đúng base, revision tiếp theo thì append. Frame trùng bỏ. Offset sai, prefix lệch hoặc thiếu revision thì lấy draft.snapshot, không nối đoán. Tránh chia code point UTF-8.
- Khi queue nghẽn, thay các append chưa gửi bằng snapshot mới nhất có revision. Khi bản bền tiến, bỏ phần đã phủ, giữ suffix đã kiểm tra. Khi turn kết thúc, canceled hoặc lỗi thì flush trạng thái chính thức và clear overlay. Không sửa lại message đã hoàn tất bởi frame trễ.
- Private dùng cùng DTO và thuật toán resume, lưu cursor theo peer và chat. Có thể lấy tail mới khi host không giữ đủ replay. Không bật uploader cho project private. Overlay cục bộ trên desktop cũng phải có đường IPC riêng nếu muốn cải thiện local.

## 6. Command và side effect

Client tạo command_id trước khi lưu local intent, kể cả lệnh có attachment. Host lấy principal ổn định gắn thiết bị được phép, kiểm scope và kiểm attachment đã hoàn tất. Key dedup gồm principal ổn định, chat_id và command_id. Không dùng session ID ngắn hạn làm thành phần key. So fingerprint của intent chuẩn hóa khi retry.

| Từ | Điều kiện | Tới và hành vi |
|---|---|---|
| local_draft | Người dùng bấm gửi khi có đường khả dụng | sending, lưu key và nội dung trước khi gửi |
| sending | Host persist intent cùng dedup, có thể phục hồi hàng chờ | accepted_host, trả cùng trạng thái khi retry |
| accepted_host | Worker kiểm tra lại quyền và claim lệnh bền | dispatching, đánh dấu trước khi gọi provider |
| dispatching | Nhận tham chiếu provider | running, gắn turn ID khi đã biết |
| dispatching | Crash hoặc timeout sau ranh giới gọi ra ngoài | unknown, truy vấn provider nếu hỗ trợ. Không tự phát lệnh mới |
| running | Kết thúc, lỗi hoặc hủy | done, failed hoặc canceled. Bản ghi kết quả thay bubble cũ |
| accepted_host | Grant mất trước dispatch | rejected, không chạy |

Để tránh hai ledger tranh quyền, gateway dùng inbox SQLite làm điểm nhận bền rồi chuyển vào ledger engine bằng cùng ID. Nếu crash sau append Loro trước khi đánh dấu đã chuyển, tìm theo ID trong ledger và phục hồi mapping. Đường thực thi phải kiểm claim bền trước side effect. Không ghi nhận ACK ngay sau khi đưa vào channel RAM. Giữ tombstone dedup cho cả vòng đời chat ở v1. Nếu chat đã xóa, từ chối mọi retry cũ.

Lệnh edit và approval mang expected_revision hoặc request_id. Sai phiên bản trả conflict, không ghi đè. Khi tắt host, giữ bản nháp ở viewer. Terminal input và quyết định approval không xếp hàng xuyên kết nối.
