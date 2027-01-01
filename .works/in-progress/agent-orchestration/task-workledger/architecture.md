# Kiến trúc Task và WorkLedger

[Task và WorkLedger](README.md) · [Kiểm thử](acceptance.md)

## Điểm nối với Zeron hiện tại

Các dòng dưới đây mô tả code tại `3da81df14`. Phần sau là thiết kế đề xuất.

| Điểm nối | Hiện trạng cần giữ |
|---|---|
| [DelegatedTask](../../../../crates/proto/src/delegation.rs) | Có parent, turn, child, result, status và delivery state. Kết thúc thực thi và chuyển kết quả là hai trạng thái riêng. |
| [Supervisor](../../../../crates/engine/src/delegation.rs) | Theo dõi, gom kết quả, đánh thức parent, ghi trạng thái delegation dạng JSON. Không dùng file này làm nơi chia sẻ Task mới. |
| [MCP delegation](../../../../crates/mcp/src/tools/delegation.rs) và [tools](../../../../crates/mcp/src/tools.rs) | Có check quan hệ chat, gửi hàng loạt, task_status và cancel_task. Giữ tương thích với chat không gắn Task. |
| [Registry](../../../../crates/doc/src/registry.rs) và [sync store](../../../../crates/sync/src/store.rs) | Registry có row, operation và clock từng trường. Cần kiểm tra tương thích với kind mới. |
| [Edge registry](../../../../edge/src/registry-core.ts) và [runner](../../../../edge/src/registry-runner.ts) | MAX_OP_BYTES là 16 × 1024, kiểm tra hiện dùng độ dài JSON.stringify. Runner giới hạn kind được đọc và ghi. Không mặc định Cloud có quyền Task. |
| [Codex](../../../../crates/harness/src/codex/mod.rs), [Claude](../../../../crates/harness/src/claude/wire.rs), [Pi](../../../../crates/harness/src/pi/mod.rs) | Có dấu hiệu liên quan tới compact ở các mức khác nhau. Chưa chứng minh cả ba đều cho phép chen context vào giữa lượt. |

## A. Ghi và đọc Task dùng chung

[Chuẩn nội dung Task](README.md) quy định những gì agent và người dùng cần thấy. Phần dưới mô tả cách thử lưu trữ. Các khái niệm về giao dịch và phiên bản dữ liệu là chi tiết nội bộ, không phải trường agent phải điền.

1. UI hoặc tool gửi phần cần đổi và ID đích. Engine xác định chat thực hiện, kiểm tra quyền và đọc trạng thái hiện hành.
2. Engine chỉ ghi phần liên quan. Thay đổi của A trên F-01 không được ghi đè thay đổi của B trên F-02. Hai note mới đều phải còn sau khi hai chat ghi đồng thời.
3. Engine báo kết quả ghi, kèm thông tin chưa lưu hoặc xung đột nếu có. Nếu mất thông báo, chat mở lại Task vẫn đọc được trạng thái mới nhất đã lưu.
4. Khi cần tiếp tục, engine dựng văn bản từ dữ liệu đã lưu. Agent có thể đọc sâu qua read_task và tra tin gốc bằng read_chat nếu có quyền.

### Phương án lưu cần kiểm chứng

Đề xuất bổ sung ba loại dòng vào registry gồm `tasks`, `taskItems` và `taskNotes`. Mỗi mục và mỗi ghi chú có ID riêng. Cần kiểm tra client cũ, quyền runner, kích thước operation và việc đọc khi máy tạo Task đang ngủ. Lưu theo dòng giảm xung đột giữa các mục khác nhau. Nó chưa giải quyết hai người cùng sửa một mục.

Để thử trên một máy, có thể dùng một engine điều phối ghi và SQLite cục bộ. Với cách này, thử ghi trạng thái cùng lịch sử trong một giao dịch, phát thông báo sau commit và dùng ID thao tác khi cần chống ghi trùng. Chưa chọn schema vật lý, bảng lịch sử riêng hay cơ chế ghi đa thiết bị. WorkLedger là góc nhìn theo thời gian của những cập nhật có ý nghĩa.

| Tình huống | Kết quả cần đạt |
|---|---|
| Cùng sửa một item từ bản đọc cũ | Phát hiện xung đột và cho đọc lại trước khi áp thay đổi. Không âm thầm ghi đè |
| Hai chat cập nhật tiến độ | Từng chat ghi outcome vào item tương ứng. `now` là tóm tắt chung, không thay cho dữ liệu từng mục |
| Quyết định thay đổi | Thêm Note mới, giữ nội dung và nguồn cũ. Hiển thị quyết định nào đang có hiệu lực |
| Đổi goal hoặc doneWhen | Hiển thị bản trước và sau. Chat tiếp tục phải thấy nội dung mới |
| Ghi lỗi hoặc mất kết nối | Báo chưa xác nhận. Đọc lại và đối chiếu trước khi thử lại |
| Máy cũ thiếu hỗ trợ | Báo giới hạn rõ ràng, giữ nguyên hành vi chat và delegation cũ |

### Nguồn của ghi chú

Dùng `source: {chat, message}` khi có tin gốc. Nếu nguồn không đọc được, giữ nội dung đã lưu và báo giới hạn. Tên commit, đường dẫn và kết quả test có thể ghi bằng chữ trong outcome hoặc Note. Áp dụng quyền và chính sách lưu trữ hiện có của nguồn.

## B. Giữ ngữ cảnh qua compact

**Ghi sớm.** Lưu lời dặn, quyết định và cách thử hỏng khi biết. Trước bàn giao, ghi kết quả vào outcome và bước tiếp theo vào now. Đừng đợi đến khi adapter báo compact mới ghi.

**Nhận biết.** Mỗi adapter cần chứng minh ba khả năng riêng là phát hiện compact, có điểm chèn sau compact, và biết chính xác agent đã nhận gì. Kiểm chứng riêng manual compact, auto compact giữa tool calls, mở phiên mới, resume và đổi provider. UI hiển thị “đã compact” chưa đủ chứng minh agent đã nhận lại Task.

**Dựng gói.** Chọn dữ liệu theo việc chat đang làm và quyền hiện tại. Ghi rõ Task nào đang mở. Đưa lại goal, doneWhen, lời dặn còn hiệu lực, quyết định và cách đã thử hỏng, sau đó là now và chi tiết các mục còn mở. Tóm tắt mục đã xong trong một dòng. Nếu chat nhận việc kiểm tra, lấy cả outcome của những mục đã sửa.

Nếu ngân sách không đủ, ưu tiên ràng buộc và phần việc liên quan. Nêu phần đã lược và cách lấy tiếp. Không cắt lời dặn đến mức đổi nghĩa. Khi bản đọc đã cũ, lấy lại các thay đổi trước khi kết luận.

**Cung cấp.** Khi có hook được xác minh, gửi qua kênh context do harness hỗ trợ trước bước tiếp theo. Dùng khóa gồm workId, chatId, providerSession, lần compact và mốc cập nhật Task để tránh gửi trùng. Nếu mất hook, gắn chỉ dẫn đọc Task tại điểm mở lượt tiếp theo và cho phép đọc thủ công. Ghi rõ khoảng trống giữa compact và lượt kế tiếp. Khi hook không đáng tin, không tuyên bố bảo đảm phục hồi giữa lượt.

**Kiểm tra độ mới.** Khi thử nghiệm, phân biệt mốc đã gửi với mốc agent đọc qua tool. Đọc chưa chứng minh agent tuân thủ. Kiểm tra bằng hành vi trong bài thử. Nội dung note, diff và transcript được đánh dấu là dữ liệu có nguồn. Không chuyển lời của child thành chỉ thị hệ thống hoặc quyền thực thi.

## C. Liên kết delegation và bảo mật

- Tạo assignment với Work ID tùy chọn. Chỉ cấp quyền tối thiểu cho chat nhận đúng phạm vi. Nếu liên kết thất bại, báo rõ assignment nào đã chạy và assignment nào chưa thể đọc Task. Không báo thành công giả cho cả batch.
- Không coi đường dẫn, ID có trong prompt hoặc cùng project là bằng chứng được phép đọc. Kiểm tra quyền khi đọc lịch sử và mở tin nguồn. Không chuyển tiếp credentials hay raw log sang chat khác.
- Supervisor chuyển final reply về parent. Task ghi liên kết tới kết quả theo assignmentId. Khi thiếu reply, ghi rõ và giữ đường dẫn chat. Đối chiếu sau restart để tránh ghi trùng.
- Gỡ quyền làm mất hiệu lực các lần đọc và ghi tiếp theo. Không thể thu hồi nội dung provider đã nhận. Xác định rõ phạm vi trước khi chia sẻ.
