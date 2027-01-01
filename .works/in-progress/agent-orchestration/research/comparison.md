# Đối chiếu theo bài toán

[Lựa chọn của Zeron](../decisions.md)

Đây là tổng hợp các khảo sát tại mốc đã lưu. “Chưa thấy” chỉ phản ánh phạm vi khảo sát. Không xếp hạng tốc độ, mức ổn định hoặc độ đầy đủ sản phẩm.

| Hệ thống | Phần cần học | Phần chưa đưa vào đợt này |
|---|---|---|
| T3 Code | Tìm chat, pending request, queue, theo dõi kết quả, bộ đo | Output schema bắt buộc cho mọi việc |
| BB | Project, môi trường, thread, hướng dẫn CLI | Gắn workflow cố định cho mọi chat |
| Synara | Tạo nhiều chat, nhận diện đích và quan hệ | Nhiều hệ thống công việc chồng nhau |
| Reina | Chuyển kết quả bền vững, giới hạn tải, profiles tùy chọn | Giao sâu nhiều tầng |
| Zoes | Theo dõi thay đổi, vòng đời thực thi, recovery | Ticket scheduler và board |

## Một yêu cầu, các đường gọi khác nhau

| Ý định | T3 Code | BB | Synara | Zeron đề xuất |
|---|---|---|---|---|
| Giao việc | delegate_task | thread spawn --parent-self | create_threads | delegate_work |
| Mở riêng | t3_thread_launch | thread spawn | create_thread(s) | start_chats |
| Nhắn tiếp | t3_thread_send | thread tell | send_message | send_messages |
| Tìm | t3_thread_list, t3_thread_search | thread list, search | list_threads | list_chats |
| Đọc | t3_thread_read | thread show, output | read_thread | read_chat |
| Dừng | task_cancel, t3_thread_interrupt | thread stop | interrupt_thread | stop_chat |

Bảng ghép theo mục đích gần nhất. Không giả định cùng mặc định, quyền hay cơ chế delivery. Trước khi dùng làm đặc tả, kiểm tra lại handler của phiên bản đích.

## T3 Code · cd3b7437

Điểm đọc trong bản khảo sát gồm apps/server/src/mcp/toolkits/thread, toolkits/orchestrator, packages/contracts/src/orchestratorMcp.ts và evals/mcp-tool-use.

- Tách tìm thread khỏi đọc transcript giúp agent giảm lượng lịch sử phải tải. Zeron ưu tiên query tiêu đề và filter trong list_chats trước khi làm tìm văn bản.
- Queue và pending request giải quyết hai trạng thái khác nhau. Nếu câu trả lời nằm trong queue sau lượt đang chờ, cả hai phía có thể đứng yên. Dùng ca Q24 để kiểm tra.
- Theo lần khảo sát, t3_thread_send có outputSchema, t3_submit_output nhận dữ liệu và t3_thread_wait trả kết quả. delegate_task thông thường không bắt buộc outputSchema. Điều này cho phép tách yêu cầu máy đọc kết quả khỏi việc lưu Task.
- Bộ đo đóng gói tình huống, vai trò caller, lịch sử và kỳ vọng. Học cách ghi trace và đo lựa chọn thực tế. Giữ handler Zeron thật và giả lập RPC đích. Không suy ra tính đồng thời thực từ máy trạng thái mô phỏng.

Khi chuyển testcase, thay danh từ theo ngữ nghĩa và kiểm tra cả ngữ cảnh CLI ngoài chat. Bỏ yêu cầu đặc thù workflow T3 nếu không có hành động tương ứng.

## BB · 5e65d275f5

Điểm đọc trong khảo sát gồm apps/cli/src/commands/thread, apps/server/src/services/threads, packages/templates và các plugin workflows, tasks, concurrency-limit, side-chat.

Một lệnh spawn có thể tạo thread độc lập hoặc gắn quan hệ cha qua tùy chọn. Cách này ngắn cho người quen CLI. Zeron có lịch sử create_chat mặc định giao việc nên đề xuất tách hai ý định để agent không phụ thuộc vào một cờ dễ bỏ sót. Đo đối chiếu bằng H01, H02 và D11.

BB gợi ý phân biệt nơi làm việc với cuộc hội thoại. Khi liệt kê hai chat cùng repo cần hiện machine, project và checkout đủ rõ. Đừng suy ra hai child khác chat thì worktree cũng tách. Đưa điều kiện isolation vào đầu vào và trả đích thực dùng.

Việc BB có plugin Tasks không buộc Zeron xây board. Nhu cầu lưu lời dặn qua compact và chia sẻ tiến độ phải được kiểm chứng riêng.

## Synara · 28977a6

Khảo sát ban đầu đối chiếu DELEGATION.md, CONTEXT.md và apps/server/src. Giao diện create_thread(s), send_message, list_threads, read_thread và interrupt_thread giúp nhìn rõ chuỗi tạo, tìm lại và điều khiển một cuộc trò chuyện.

Điểm áp dụng là giữ batch khi người dùng cần nhiều agent độc lập. Chọn một tên cho mỗi ý định và mảng từ một phần tử. Trả kết quả theo index kèm đích và lỗi. Khi một phần tử bị lỗi sau tạo, caller giữ lại ID để tiếp tục. Đo số cuộc gọi và số lần retry thừa so với API đơn.

Không kết luận từ tên tool rằng một thread có cùng quy tắc parent, wake hay retention với Zeron. Queue và approval phải theo hợp đồng riêng của engine Zeron.

## Zeron Reina · profiles và delivery

Khảo sát chi tiết tại `1a47fada9`. Mốc `607f68fa1` đã có thêm dữ liệu liên quan TaskStep và finding nhưng chưa khảo sát lại toàn bộ vòng đời. Bản upstream dùng để so sánh ban đầu là `b2ee6d1b9`, trước khi #1597 bổ sung supervisor, chuyển kết quả, Waiting và phục hồi. Dùng code Zeron hiện tại để đánh giá tính năng còn thiếu.

Các ý đáng giữ gồm profile tùy chọn để lặp lại cấu hình, kế thừa cấu hình có giới hạn quyền, giới hạn số việc được chạy, trả kết quả bền vững và xử lý khi cấp dưới kết thúc. Zeron đã có supervisor và DelegatedTask. Trước khi thêm một lớp điều phối khác, thử các ca A1/A2, retry sau crash và dừng parent trên cơ chế đó.

Không cần bật nested delegation để kiểm thử độ bền. Nếu nhu cầu đổi, phải xác định cách truyền hủy, quota, approval, câu hỏi và kết quả qua từng cấp. Profile không được tự cấp quyền và không biến nhãn reviewer thành vai trò hệ thống.

## Đối chiếu cơ chế thực thi theo các mốc khảo sát trước

Dùng bảng này để truy lại căn cứ khi thiết kế test. Đường dẫn thuộc repo và commit ghi trên từng hàng. Không dùng thông số của các bản này làm mặc định mới cho Zeron.

| Mốc và điểm đọc | Cơ chế đáng giữ | Giới hạn và phép thử cho Zeron |
|---|---|---|
| Reina `1a47fada9`, `crates/engine/src/doc_host_delegation.rs` phần admission, settlement và revival. Test tại `crates/engine/tests/thread_tools.rs` | Tra retry trong vùng điều phối trước khi tạo child. Watcher xét queue, reply, child và wake chưa nhận. Có thể đề nghị giao lại wake sau restart | Giới hạn theo chat không kiểm soát tổng tải. Cancel không tự dừng cháu. Kiểm tra riêng điều kiện kết thúc và phạm vi dừng |
| T3 `298751610b`, `apps/server/src/mcp/OrchestratorMcpService.ts` và `apps/server/src/orchestration-v2/DelegatedCompletionDelivery.test.ts` | Tách định danh task, thread, lượt và chuyển kết quả. Lấy cursor trước khi đọc trạng thái để tránh hụt sự kiện. Hết thời gian wait vẫn có đường gửi kết quả | Thử hoàn thành đúng giữa đọc và đăng ký chờ. Kiểm tra lại quyền lúc thực thi lệnh dừng |
| T3 cùng mốc, `apps/server/src/peer/RemoteDelegation.ts` | Khởi chạy remote, đăng ký local, đối chiếu lúc boot và theo dõi yêu cầu dừng còn thiếu | Hai máy không commit cùng lúc. [Thử mất mạng sau launch](../delegation/recovery.md) |
| BB `da3e60b81`, trong `apps/server/src/services/threads/` đọc thread-create.ts, thread-default-policy.ts và thread-parent.ts | Tách nơi chạy với quan hệ cha. Giữ lựa chọn workspace tường minh và kiểm tra cấu hình provider | Nhiều đường Git tạo worktree mới. Kiểm tra trường hợp chia sẻ folder thường và từ chối fallback làm tăng quyền |
| BB cùng mốc, queue-waits.ts, thread-send.ts, child-thread-notifications.ts và restart-resume.ts | Giữ tin chờ có cơ chế nhận xử lý, phân biệt steer đến muộn, chỉ resume khi đủ điều kiện | Gộp thông báo không tự bảo đảm ACK. Thử lỗi báo parent khi child đã xong và restart khi còn pending input |

Một đối chiếu bổ sung là [PR upstream #1474](https://github.com/zeronsh/zeron/pull/1474) tại `fee46073e`. Trong cây mã PR, `crates/engine/src/orchestration/derive.rs` suy trạng thái từ độ mới báo cáo, hoạt động và yêu cầu còn mở. Đường report.rs có thể trả ID dù xếp báo cáo lỗi. Đây là lý do thử lỗi sau khi lưu kết quả nhưng trước khi chuyển tin. PR này không phải phụ thuộc triển khai.

## Zoes · 9d3f7a01

Các đường dẫn dưới đây thuộc packages/pocketd/internal trong repo Zoes cùng cấp với Zeron.

| Code | Quan sát | Gợi ý cho Zeron |
|---|---|---|
| proto/ticket.go, board/scheduler.go | Ticket có prompt, priority, labels, comment, lịch sử. Board khởi chạy session, lưu agent, terminal và worktree, theo dõi PR trong điều kiện phù hợp | Phân biệt đóng ticket với hoàn thành lượt |
| orch/types.go, orch/decide.go | Delegation có TaskID, parent, child, brief, result. Kiểm tra độ sâu và concurrency | Giữ assignmentId và tình trạng xếp hàng |
| orch/engine.go, orch/worker.go | Quyết định, transaction, outbox và phục hồi effect đang chạy | Đối chiếu trước khi chạy lại side effect |
| orch/work.go, orch/reactors.go | Lấy bước gần đây từ task list hoặc tool call. Có thể lấy PR, diff và branch tùy môi trường | Ghi kết quả liên quan vào outcome nếu hữu ích |
| sim/notes.go | Chú thích người dùng ghim trên màn hình thiết bị, có phản hồi | Khác phạm vi Note lưu quyết định trong Task |
| orchhost/tasks.go, config/settings.go | Chọn máy theo điều kiện, có giới hạn độ sâu và số agent | Tham khảo cho giai đoạn quản lý tải |

Ticket và delegation có bảng riêng. Trong đường chạy đã khảo sát, board liên kết qua session, không thấy quan hệ bắt buộc một Ticket ứng với một Delegation. Một session có thể tiếp tục giao nhiều việc.

### Ba cơ chế cần đối chiếu khi thiết kế nhiều máy

- Trong orch/engine.go, engine tính quyết định, ghi thay đổi và các thao tác chờ trong transaction, rồi đánh thức worker sau commit. Với lệnh có lưu receipt, engine tra replay theo ID. Trong orch/worker.go, một số lần launch dở được đánh dấu retired khi không thể xác định an toàn để chạy lại.
- sharework/place.go lọc máy được phép có project, provider khả dụng và không chịu áp lực bộ nhớ cao. Thuật toán xét CPU, RAM sau reservation và ưu tiên máy gọi nếu chênh lệch nhỏ. sharework/store.go xét đầu hàng đợi theo thứ tự toàn cục. Ca X04 kiểm tra rủi ro việc chờ một OS làm thiết bị khác rảnh. Không sao chép các ngưỡng của Zoes khi chưa đo trên Zeron.
- move/task.go dùng PackFor để so refs, PlaceTask chuẩn bị checkout, TaskResult so cây đầu và cuối, FetchTask đưa kết quả về nhánh riêng. Điều này gợi ý tách retry chuyển thay đổi khỏi retry agent. Chưa xác minh đầy đủ chính sách lọc file trên mọi đường chuyển.

Xem [thiết kế Zeron và các ca kiểm chứng](../execution.md).

Đừng đánh đồng task list của agent, Goal của provider, comment của ticket và sổ tiếp tục qua compact. Bằng chứng hiện có chưa cho thấy Zoes tự khôi phục toàn bộ lời dặn, phương án thất bại và tiến độ theo hai mục tiêu của Zeron. Do đó chưa cần thêm Ticket vào Zeron để làm thử nghiệm A/B.

### Chuyển phiên giữa hai máy

Zoes tại `9d3f7a01`, thư mục `packages/pocketd/internal/move/`, có luồng chuyển phiên riêng với luồng giao việc.

- `manager.go` ở advance đợi hoặc ngắt công việc, chặn tin mới vào lượt cũ và giữ tin chờ. openThere chuẩn bị phiên đích, lưu agent ID mới, cấu hình rồi đóng agent nguồn. deliver xử lý các tin đã giữ.
- `pack.go` dựng trạng thái thay đổi qua Git index tạm. Cần kiểm thử riêng việc giữ chính xác ranh giới staged và unstaged.
- `transcript.go` có đường tìm phiên Claude Code và Codex. Manager còn có chế độ SummaryOnly. Khi có nhiều phiên trong cùng thư mục, Zeron cần chứng minh mình nối đúng phiên trước khi tiếp tục.

[Thiết kế Teleport](../teleport.md) học cách tách đóng gói, khôi phục và chuyển tin. Thứ tự mở đích rồi đóng nguồn tự nó chưa chứng minh được quyền chạy duy nhất khi có sự cố mạng.
