# Kế hoạch kiểm chứng và điều kiện phát hành

[Trang đầu](README.md) · [Mã PR](plan.md) · [Vận hành](operations.md)

Các ca dưới đây là yêu cầu kiểm thử cho từng PR. Chưa có kết quả benchmark Koala. Test dùng dữ liệu tổng hợp và thư mục tạm, không trỏ engine thử nghiệm vào store đang chạy của người dùng.

## 1. Môi trường tái hiện

- U có host M, viewer V, desktop P. U2 có project và chat trùng tên. U2 có thể gửi cùng chuỗi resource ID trong fixture negative test. Tạo ba project độc lập L-local, D-private và A-cloud có chat C cho các ca kiểm thử tự động. Hai profile cùng cài đặt có key riêng. Chạy thêm server thứ hai với user ID trùng để test cache partition.
- Provider giả phát định kỳ text, emoji, dấu tiếng Việt, tool, approval và kết thúc. Có nút dừng trước/sau khi nhận lệnh, đếm side effect theo ID độc lập với ledger. Một lượt phát nội dung có chuỗi đánh dấu riêng ở cwd, policy, secret, terminal và raw output.
- Test dùng clock điều khiển được, khả năng drop, nhân đôi, reorder frame, ngắt sau commit, tạm ngưng writer, ép storage đầy, hủy task và thay generation. Dùng loopback cho test lặp. Dùng máy thật để xác minh callback, keychain, PKCE, sleep, reconnect và UI.
- Ghi ID build, feature flags, OS, phần cứng, network profile, kích thước doc, số chat, route, lần warmup và thời điểm bắt đầu. Không so p95 của hai máy khác cấu hình rồi kết luận nhanh hơn.

## 2. Hợp đồng và quyền

| ID | Bước gây lỗi | Kết quả phải thấy |
|---|---|---|
| W01 | Serialize fixture v1 qua Rust, Swift và Kotlin, bao gồm seq > 2^53 và ký tự nhiều byte | Giữ đúng seq, thứ tự, offset và loại frame |
| W02 | Client N−1 thiếu draft capability, major không hỗ trợ, row lạ | Bản cũ vẫn đọc commit nếu tương thích. Nếu không hỗ trợ thì dừng cursor và báo nâng cấp |
| W03 | Đưa chuỗi canary vào các trường cấm rồi mở tail, live, replay, error và push | Không có giá trị cấm trong payload, DB Cloud, log hay metadata. Text do user chủ động gửi vẫn hiển thị theo quy tắc |
| A01 | Google callback sai state, nonce, issuer, audience hoặc code hết hạn, GitHub callback lẫn provider | Không tạo session, không đổi profile. Không tiết lộ chi tiết token |
| A02 | Exchange thiếu verifier, replay cùng code ở hai máy và quay lại app sau logout | Tối đa một session đúng thiết bị. Callback cũ không mở lại profile |
| A03 | Hai identity cùng email, GitHub không có email, link tới tài khoản khác, unlink cuối | Không gộp ngầm. Link sau xác nhận, conflict rõ ràng, giữ đường đăng nhập cuối |
| A04 | Hai cửa sổ refresh đồng thời, response mất và token cũ bị dùng lại | Có một refresh owner. Phát lại bị thu hồi family, không tác động session máy khác |
| A05 | Hai máy quét QR, offer hết hạn, sai fingerprint, người dùng từ chối | Chỉ đúng peer được duyệt có grant. Sai fingerprint dừng trước gửi mã |
| G01 | Gọi method chưa đăng ký, thiếu principal trong task con, peer gửi tùy chọn auto-approve | Từ chối trước side effect, không rơi về Local |
| G02 | Login mới xem C, thử run, terminal, file ngoài root và approval sai request | Lịch sử U đọc được. Quyền điều khiển riêng bị từ chối tới khi đúng grant |
| G03 | Revoke khi đang stream, queue có lệnh chưa chạy, giả lập mất kênh Cloud | Host online ngắt quyền ngay khi nhận revoke. Host đứt kênh không nhận lệnh mới sau deadline. Không tự chạy lại |
| G04 | Logout U rồi login U2, callback và upload cũ tới trễ, còn cặp private đã duyệt | Không có dữ liệu chéo, private tiếp tục với credential riêng, không tự chuyển grant |

## 3. Transport, command và sync

| ID | Thí nghiệm | Tiêu chí |
|---|---|---|
| T01 | Mở sidebar 1, 28, 56, 80 chat, mở cùng C ở hai cửa sổ, đóng lần lượt | Một WSS chính cho profile Cloud, một observer live dùng chung, không xoay slot vì số chat. Không rò task khi đóng |
| T02 | Replay 50 MiB theo nhiều trang trong khi phát draft, subscriber ngừng đọc | Bộ nhớ trong quota. Chat active tiếp tục tiến, control đi được, consumer chậm có thể resume |
| T03 | Đẩy frame quá hạn mức, chunk trùng hoặc sai thứ tự, credit nhỏ hơn frame, cancel giữa frame | Không deadlock, không tăng bộ nhớ vô hạn. Stream sibling không bị hỏng |
| T04 | Chặn toàn bộ endpoint Zeron/Koala và STUN của app, dùng private LAN, Tailscale, SSH | Ghép, xem, chạy, resume được khi đường tương ứng có mạng. Không có request Koala ngoài ý muốn. Phân biệt lưu lượng do Tailscale tự vận hành |
| T05 | Chuyển direct ↔ relay 100 lần, tạo hai candidate, host sleep rồi wake và app vào nền | Không lùi UI, duplicate command hoặc overlay kéo dài. Không chuyển private sang relay |
| C01 | Drop ACK sau khi host nhận, retry cùng K qua đường khác, gửi trùng đồng thời | Trả cùng kết quả và chỉ một intent. Provider giả không nhận thêm lệnh |
| C02 | Cùng K đổi payload hoặc đổi grant, attachment chưa ready | Từ chối, không chạy nhầm hoặc bỏ file |
| C03 | Crash sau lưu inbox trước append, sau append trước claim, sau provider nhận trước ghi mapping | Hai trường hợp đầu phục hồi theo ID. Trường hợp cuối hiển thị unknown nếu không đối chiếu được, không chạy lại tự động |
| C04 | Approval đã hết hạn, terminal rớt giữa input và ACK | Không replay input hoặc trả lời approval cũ |
| S01 | Kill sau từng commit T1, sau tạo outbox, sau VPS commit trước ACK | Sau reconnect cả ba phía hội tụ logical projection, không mất commit hoặc tăng seq vì retry |
| S02 | Compact lúc viewer offline, nhận row trùng, gap, vượt floor, V lớn hơn S | Replay đúng phần thiếu hoặc tải snapshot. UI không lùi vì bản trực tiếp đi trước |
| S03 | Draft sai offset Unicode, draft trùng, commit đến giữa lúc stream, cancel rồi nhận frame cũ | Không cắt ký tự, lặp prefix, hồi sinh draft hay dùng draft để approve |
| S04 | Edit message cũ khi viewer đang tải trang kế, xóa chat trong lúc restore cache | Trang lỗi thời bị loại, giữ vị trí đọc nếu có thể, tombstone không bị đảo ngược |
| S05 | Hết disk host, quota VPS, offline lâu, disable rồi enable cùng project | Không ACK giả, không upload bằng sync_id cũ, trạng thái chưa lưu hiển thị rõ |
| S06 | Host ngủ, login trên thiết bị trắng cache, đọc lịch sử và soạn prompt | Thấy đúng watermark Cloud, file có quyền đọc được, prompt giữ local đến khi user gửi |

## 4. Di trú và backend

| ID | Thí nghiệm | Tiêu chí |
|---|---|---|
| M01 | Fresh install không có WorkOS. Login thất bại khi local agent đang chạy | Vẫn mở profile local, không gọi org cũ hay dừng agent |
| M02 | Backup DB có WAL, import 2 lần và kill giữa hai chat | Manifest resume đúng, count và hash ổn định, nguồn không thay đổi |
| M03 | Mobile đổi owner, forget một profile, mở lại private và local | Chỉ xóa đúng profile đã xác nhận. Sentinel còn nguyên |
| M04 | Import một phần, file thiếu, parent không thuộc phạm vi, nguồn cache thiếu trang | Báo partial, không mở quyền sang project khác, không tự chạy pending |
| M05 | Rollback trước và sau ghi mới | Không có hai writer. Không âm thầm mất dữ liệu sau cutover |
| B01 | U2 gọi read, write, subscribe, relay, resume và blob của U kể cả resource trùng ID | Từ chối không rò dữ liệu, kể cả sau thay đổi quyền |
| B02 | Pool một connection, transaction U lỗi rồi chuyển U2, chạy dưới role runtime | Không còn scope cũ, policy chặn query thiếu owner |
| B03 | Kill gateway giữa commit và fan-out, deploy phiên bản kế, client cũ reconnect | Head đúng, cursor bắt kịp, không dựa vào dữ liệu RAM |
| B04 | Hai upload đặt chỗ cùng lúc, sai checksum, kill sau rename, download sau revoke | Không vượt quota hoặc trả file chưa ready, cleanup không xóa file hợp lệ |
| B05 | Restore DB và blob từ backup cũ với S thấp hơn A và grant đã revoke | Không phục hồi quyền đã thu, không mất bản host mới hơn. Ghi RPO, RTO và file thiếu |

## 5. Hiệu năng và phương pháp đo

Gắn command_id, turn_id, route generation và revision để đối chiếu trace. Trên từng máy dùng monotonic clock. Với hai máy, chạy thêm harness loopback có cùng clock hoặc ước lượng offset qua nhiều lần ping rồi công bố sai số. Không trừ timestamp từ hai đồng hồ chưa hiệu chỉnh. Đo lần vẽ thực tế bằng callback sau render, không dùng thời điểm RPC gửi làm thay thế.

| Mã | Tải | Số cần báo |
|---|---|---|
| V01 | Cùng trace provider, commit 120 ms hiện tại so với overlay 50 ms, 33 ms | p50/p95/p99 từ delta tới paint, khoảng cách giữa hai lần vẽ, CPU, RAM, byte và journal writes |
| V02 | Cache nóng và lạnh, mở 1 và 4 chat song song, transcript 100/1.000/10.000 entry | Chờ khóa opening, load DB, import Loro, materialize, serialize, diff, paint tail và lúc full mirror sẵn sàng |
| V03 | 1/28/56/80 chat, phân biệt idle, watcher và writer. Chạy ít nhất 10 phút mỗi mẫu để thấy nhiều vòng 30 giây | Socket vật lý, logical stream, handoff reason, reconnect/phút, queue age, bytes, thời gian hồi phục |

Mỗi phép so dùng cùng máy và mạng, ít nhất ba lần lặp, báo cỡ mẫu thực cùng tỷ lệ lỗi/timeout. Tách cold start và warmup, không bỏ các lượt chưa hoàn thành khỏi báo cáo. Đo riêng user-send → host-accepted và provider-start → first-delta để phân biệt mạng với thời gian model.

**Mục tiêu thử nghiệm**, không phải số đo hiện tại. p95 delta → paint dưới 80 ms qua LAN, dưới 250 ms qua relay cùng vùng. Cache hợp lệ mở tới lần vẽ đầu dưới 100 ms p95. Đổi route khi cả hai đường ổn định có gián đoạn tối đa 1 giây trong bài 100 lần. Nếu không đạt, định vị bằng trace trước khi đổi nhịp commit hoặc tăng queue. Nếu sai số đồng hồ lớn hơn phần chênh, kết luận chưa đủ bằng chứng.

## 6. Quyết định phát hành

Chặn phát hành khi có đọc chéo tài khoản, phát lại side effect ngoài ý muốn, dữ liệu cũ bị xóa, ACK trước commit, mất quyền nhưng vẫn điều khiển ngoài cửa sổ đã quy định, hoặc private tự chuyển Cloud. Với mục tiêu hiệu năng chưa đạt, ghi số đo, nguyên nhân và giới hạn phạm vi rollout. Không công bố đạt KPI khi chỉ chạy unit test.

Mẫu biên bản cho từng ca gồm mã, commit, nền tảng, cấu hình mạng, dữ liệu seed, hành động, quan sát mong đợi, kết quả thật, pass/fail/blocked, đường dẫn log đã lọc, người phụ trách và bước tái hiện. Đánh dấu blocked khi thiếu thiết bị, IdP hay VPS, không biến thành pass.
