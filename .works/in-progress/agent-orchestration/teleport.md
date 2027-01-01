# Teleport · tiếp tục một chat trên máy khác

[Kiến trúc](architecture.md) · [Thực thi nhiều máy](execution.md) · [Nơi chạy](environment/placement.md) · [Roadmap](roadmap.md#teleport)

**Phạm vi ngày 01/01/2027.** Đưa Teleport vào thiết kế Distributed Agent Execution. Mục tiêu là giữ một cuộc hội thoại xuyên thiết bị, mang theo phần việc đang dở và cho phép tắt máy nguồn sau khi chuyển thành công. Chưa triển khai. Các lựa chọn giao diện, giao thức chuyển quyền và thứ tự thử bên dưới là đề xuất.

## Tình huống người dùng

Chat C đang sửa đăng nhập trên MacBook A. Có hai file đã stage, một file còn chỉnh sau khi stage, một file test mới và một lệnh test đang chạy. Người dùng chọn **Teleport to → Mac Studio B**.

1. Zeron kiểm tra B và hiển thị repo, nhánh, phần thay đổi sẽ chuyển, file bị bỏ qua, provider, khả năng nối phiên và việc còn chạy. Nếu đích không đủ điều kiện, A tiếp tục bình thường.
2. Người dùng chọn thời điểm chuyển. Khi đến mốc an toàn, A ngừng nhận lượt mới và lưu tiến độ. Tin gửi trong lúc chuyển vẫn hiện trong chat với trạng thái chờ.
3. B chuẩn bị checkout riêng, đối chiếu code, lịch sử và ngữ cảnh. B chưa được phép cho agent thực hiện công việc.
4. Sau khi chuyển quyền được xác nhận, B nhận các tin chờ theo thứ tự và tiếp tục từ điểm bàn giao. Nếu chưa có lệnh cần xử lý, chat ở trạng thái rảnh. Không tự gửi lại prompt cuối.
5. Chat hiển thị “Đã chuyển từ MacBook sang Mac Studio”, cách khôi phục phiên, phần bị bỏ qua và việc cần kiểm tra tiếp. Chỉ báo có thể tắt A khi B đã nhận đủ dữ liệu cần thiết, quyền chạy và trách nhiệm xử lý tin chờ.

### Chọn thời điểm

| Lựa chọn đề xuất | Khi nào chuyển | Nếu đang bị chặn |
|---|---|---|
| Move when idle · mặc định đề xuất | Chờ lượt hiện tại kết thúc, giữ các tin mới cho sau bàn giao | Hiện câu hỏi, lệnh nền hoặc thao tác còn ghi file |
| Move now | Yêu cầu ngắt lượt và đợi xác nhận đã dừng an toàn | Nếu chưa xác nhận được, giữ ở trạng thái chờ |
| Move after current work | Chờ cả các Assignment liên quan và kết quả còn nợ | Cho xem từng việc đang chờ và lý do |

Khi chuyển giữa lượt, bản bàn giao ghi rõ phần đã làm và lệnh nào bị ngắt. Không chuyển RAM, PID, terminal, socket hay tiến trình build. Test bị ngắt có kết quả chưa biết. Không tự phát lại deploy, migration hoặc lệnh có tác động bên ngoài. Nếu còn tiến trình có thể ghi vào checkout, cần dừng an toàn hoặc hoãn chuyển.

## Ranh giới với các tính năng khác

| Ý định | Cơ chế | Quyền chạy chat C sau thao tác |
|---|---|---|
| Dùng điện thoại điều khiển C | Remote Control | Vẫn ở A |
| Giao một phần việc cho B | Delegation và Placement | C ở A, child chạy ở B |
| Đưa code tới B | Workspace Transfer | C vẫn ở A |
| Tách một cuộc hội thoại | Branch | Tạo chat khác, C giữ nguyên |
| Tiếp tục chính C trên B | Teleport | B tiếp quản, A không nhận lượt mới của C |

Giữ chatId logic là mục tiêu. ID provider session và tiến trình có thể đổi. Teleport không tạo Assignment mới cho yêu cầu gốc. Nếu chat có Task, giữ liên kết và quyền đã được cấp. Chat không có Task vẫn chuyển được. Không thay schema Task hay bắt buộc agent viết báo cáo.

## Dữ liệu phải xử lý

| Nhóm | Quy tắc đề xuất | Điều kiện trước khi tiếp quản |
|---|---|---|
| Lịch sử Zeron | Dùng cùng chat và mốc tin đã đồng bộ. Giữ link theo messageId | B đọc được đến mốc bàn giao, phát hiện được tin đến muộn |
| Git | Chuyển commit local chưa push, nhánh, file sửa, xóa, đổi tên và untracked được chọn | So sánh nội dung trên B. Kiểm tra index và working tree riêng nếu hỗ trợ giữ staged/unstaged |
| File đặc biệt | Rà soát ignored, symlink, submodule, file lớn và khác biệt filesystem | Hiện phần thiếu trước khi chuyển. Không báo đầy đủ nếu không giữ được dữ liệu cần thiết |
| Bí mật và môi trường | Mặc định loại trừ .env, credential, khóa riêng và cache build. Kiểm tra cả dữ liệu trong transcript và lịch sử Git | Dùng đăng nhập ở B. Nếu gói chứa dữ liệu ngoài phạm vi được phép, dừng và yêu cầu phương án khác |
| Provider | Kiểm tra adapter, phiên bản, model, công cụ và quyền ở B | Không tự đổi model hoặc nâng quyền. Không tự nối nhầm phiên khác cùng thư mục |
| Tin chờ, wake và tương tác | Giữ ID, thứ tự, tác giả và trạng thái đã xử lý | Không áp câu trả lời hay approval của request cũ lên request mới |
| Liên kết đang chạy | Kiểm tra parent, child, Assignment và nơi nhận kết quả | Khi chưa hỗ trợ chuyển trách nhiệm, đợi hoàn tất hoặc báo rõ đang bị chặn |

**File chưa lưu trong editor** có thể chỉ tồn tại trong bộ nhớ ứng dụng. Nhắc người dùng lưu trước khi chụp trạng thái. Freeze của Zeron không chặn editor hoặc tiến trình khác. Nếu phát hiện code đổi trong lúc đóng gói, hủy gói cũ và chuẩn bị lại trước khi chuyển quyền. Không ghi đè checkout đang dùng ở B hoặc xóa code nguồn để hoàn tất Teleport.

## Khôi phục ngữ cảnh

- **Native resume.** Ưu tiên khi cùng provider và adapter hỗ trợ. Xác định đúng phiên bằng ID, kiểm tra tương thích và ánh xạ đường dẫn. Chỉ chuyển dữ liệu được phép. Việc đọc được transcript không chứng minh provider có thể nối phiên. Đo bằng lượt tiếp theo trên B.
- **Context handoff.** Khi không thể nối phiên, cho người dùng xem điều gì sẽ mất và chọn tiếp tục bằng ngữ cảnh. Gồm mục tiêu, chỉ dẫn còn hiệu lực, mốc lịch sử, thay đổi đã làm, việc bị ngắt và bước kế tiếp. Nếu có Task, đọc phần liên quan bằng quyền của chat. Đổi provider cần lựa chọn rõ ràng.

Nếu người dùng yêu cầu nối phiên gốc mà không thực hiện được, giữ A hoạt động hoặc cho quay lại trước khi chuyển quyền. Không âm thầm đổi sang tóm tắt.

## Chuyển quyền thực thi

**Bất biến quan trọng nhất** là tại mỗi thời điểm có tối đa một máy được chạy lượt mới của C. Trong lúc bàn giao có thể tạm thời không máy nào được chạy. Ưu tiên trạng thái chờ có thể phục hồi hơn để A và B cùng ghi.

| Giai đoạn | Máy A | Máy B | Dữ liệu cần phục hồi |
|---|---|---|---|
| Requested / Preflight | Vẫn sở hữu C | Kiểm tra điều kiện | ID lần chuyển, chatId, A, B, lựa chọn người dùng |
| Waiting / Frozen | Chặn lượt mới, xác nhận ngừng ghi và ghi bền trạng thái khóa | Chưa chạy | Mốc lịch sử, các ID tin chờ, việc chưa xong |
| Packing / Transferring | Giữ gói đầu vào ổn định | Nhận từng phần | Định danh gói, tiến độ, phần bị loại |
| Restoring / Ready | Vẫn bị khóa | Kiểm tra checkout và khả năng resume, chưa chạy lượt | Kết quả đối chiếu và cấu hình đích |
| Ownership transferred | Mất quyền của lần chạy cũ | Có thể khởi động sau khi kiểm tra quyền mới | Chủ thể đã được xác nhận và thế hệ quyền mới |
| Completed | Chỉ hiển thị bản đã chuyển | Nhận tin chờ và báo sẵn sàng | Biên nhận, mốc xử lý tin và việc cần tiếp tục |

**Một phương án cần chứng minh.** Gắn mỗi lần chuyển với transferId ổn định và mỗi quyền chạy với một số thế hệ tăng dần. Cần một nơi có thẩm quyền duy nhất chấp nhận chuyển từ A sang B khi chủ và thế hệ vẫn khớp. A phải lưu khóa qua restart trước khi B có thể nhận quyền. Kiểm tra thế hệ ở lúc bắt đầu lượt, lấy tin khỏi queue, tự phục hồi và xử lý wake. Lệnh cũ đến muộn bị từ chối. Không chỉ dựa vào đồng hồ, heartbeat hay trường deviceId đồng bộ sau cùng.

Cần quyết định nơi xác nhận chuyển quyền và cách vận hành khi mất kết nối. Nếu chưa xác định được chủ hiện tại, cả hai giữ chờ và cho tra cứu bằng transferId. Máy đích chuẩn bị xong không tự động có quyền chạy. Không cho hai lần chuyển đồng thời cùng thắng.

### Tin nhắn và kết quả đến trong lúc chuyển

Đề xuất giữ tin mới trong hàng đợi bền có ID. A ngừng lấy tin sau mốc freeze. B đối chiếu mốc đã xử lý trước khi nhận phần còn lại. Retry dùng lại ID gốc. Một lệnh đến từ client còn thấy A là chủ phải được định tuyến lại hoặc báo chờ, không chạy ở A. Chỉ xác nhận đã nhận khi tin được lưu. Không trông cậy vào một danh sách trong RAM.

Bản đầu nên thử với top-level chat không có child đang chạy, pending approval hoặc wake chưa giao. Trước khi mở rộng, cần xác định ai theo dõi child cũ và ai tiếp nhận kết quả đến muộn. Không tự di chuyển cả cây chat. Nếu B cần đọc dữ liệu chỉ còn trên A, chưa được báo có thể tắt A.

## Retry, hủy và quay lại

| Tình huống | Xử lý |
|---|---|
| B thiếu provider, quyền hoặc dung lượng | Báo trước freeze. Không chuyển sang máy khác |
| Transfer đứt giữa chừng | Dùng lại transferId, kiểm tra phần đã nhận. Chỉ truyền tiếp cùng gói khi nguồn không đổi |
| A crash sau freeze | Khởi động lại ở trạng thái bị khóa và đối chiếu. Nếu gói còn nằm trên A đang offline, chờ A |
| B restore lỗi trước khi nhận quyền | Cho thử lại hoặc hủy. Chỉ mở khóa A khi đã xác nhận lần chuyển không thể hoàn tất muộn |
| Mất ACK lúc chuyển quyền | Đọc quyết định đã lưu. Không chạy lại trên A theo timeout |
| B đã nhận quyền nhưng provider khởi động lỗi | B giữ quyền, retry đúng bước mở phiên. Muốn về A cần bàn giao ngược có kiểm soát |
| Người dùng gửi lại cùng yêu cầu | Trả trạng thái lần chuyển cũ. Không tạo thêm checkout hoặc gửi lại prompt đã chạy |

## Điểm nối và giới hạn hiện tại

Tại Zeron `a4cea49a6`, [SetChatHost](../../../crates/engine/src/rpc.rs#L2367) gọi [set_chat_host](../../../crates/doc/src/registry.rs#L1788) để ghi deviceId. Thao tác này chưa chứng minh việc chuyển Space, cwd, queue, provider session và quyền thực thi là nguyên tử. [Runner policy](../../../edge/src/registry-runner.ts#L33) giới hạn thay đổi host của chat. Không dựa vào quyền ghi registry tùy ý từ máy đích.

Điểm đối chiếu khi thiết kế thử nghiệm gồm [khôi phục lượt](../../../crates/engine/tests/run_recovery.rs#L1799), [queue khi đổi host](../../../crates/engine/tests/message_queue.rs#L1243) và [định tuyến giữa thiết bị](../../../crates/engine/tests/device_routing.rs#L2393). Các test có sẵn không chứng minh Teleport hoạt động đầy đủ. Xem [tham khảo Zoes](research/comparison.md#chuyển-phiên-giữa-hai-máy).

## Ca kiểm chứng đề xuất

| ID | Tình huống | Điều kiện đạt |
|---|---|---|
| T01 | Chat rảnh, cùng provider, hai máy cùng commit | Một chat logic, đúng project và lịch sử, B nhận lượt mới, A không chạy |
| T02 | Lệnh chạy dở, chọn Move now | Chờ ngắt an toàn, báo rõ phần chưa hoàn tất, không tự chạy lại tác động |
| T03 | Một file có cả staged và unstaged, có file mới và file xóa | Bảo toàn đúng phạm vi đã cam kết hoặc chặn trước chuyển quyền nếu không hỗ trợ |
| T04 | B thiếu đăng nhập, toolchain hoặc dung lượng | A vẫn dùng được, lỗi nêu rõ nguyên nhân |
| T05 | Mất mạng giữa lúc gửi, nguồn thay đổi | Không ghép hai gói khác nhau, không mất code ở A |
| T06 | A restart sau freeze, ACK chuyển quyền bị mất | Không có hai máy cùng chạy. Đối chiếu được quyền hoặc giữ chờ |
| T07 | Tin mới và retry đến trong lúc chuyển | Đúng thứ tự, mỗi ID chỉ được xử lý một lần trong ca thử |
| T08 | B không thể nối phiên gốc | Cho chọn bàn giao ngữ cảnh hoặc hủy trước khi chuyển quyền |
| T09 | B lỗi sau khi đã nhận quyền, A online trở lại | A không tự resume. Khôi phục B hoặc chuyển ngược rõ ràng |
| T10 | Hai đích cùng xin tiếp quản hoặc lệnh cũ tới muộn | Chỉ một đích thắng, từ chối lệnh thuộc thế hệ cũ |
| T11 | Child đang làm, wake hoặc approval còn chờ | Chặn với lý do cụ thể khi chưa hỗ trợ. Không làm mất kết quả hoặc tự duyệt |
| T12 | File nhạy cảm, repo khác OS và đường dẫn thay đổi | Không gửi dữ liệu ngoài quyền, phát hiện sai đường dẫn trước lúc chạy |

Đây là các ca cần thử. Chưa chạy trên provider hay thiết bị thật.
