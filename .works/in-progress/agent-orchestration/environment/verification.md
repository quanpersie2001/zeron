# Ma trận kiểm chứng worktree

[Hợp đồng tạo và phục hồi](worktree.md) · [Bộ đo chung](../evaluations/architecture.md)

Các ca W bên dưới là đề xuất riêng cho dịch vụ worktree, chưa chạy. Dùng kho giả, clock điều khiển được, bộ đếm tác động và điểm dừng trước/sau từng lần ghi. Khởi động engine mới với phần dữ liệu đã lưu. Sau đó phát lại cùng khóa, đổi payload với khóa cũ và đọc trạng thái từ profile khác.

| Ca | Điểm ngắt hoặc tranh chấp | Điều cần quan sát |
|---|---|---|
| W01 | Ghi Reserved lỗi | Không tạo thư mục, nhánh hay khởi chạy setup |
| W02 | Reserved đã ghi, chưa Creating | Retry cùng key tiếp tục cùng reservation và baseSha, kể cả HEAD đổi |
| W03 | Hai yêu cầu đồng thời cùng key | Một reservation, một tác nhân tạo. Payload khác trả Conflict trước tác động |
| W04 | Đã ghi Creating, chưa rõ Git còn chạy | Chờ tiến trình cũ dừng hoặc bảo đảm nó không thể ghi tiếp. Không chạy Git lần hai song song |
| W05 | Chỉ có thư mục, nhánh hoặc admin entry | Partial, giữ hiện trạng. Không xóa hay tự nhận |
| W06 | Git đã tạo xong, chưa ghi Created | Sau restart trả Ambiguous. Không tự đóng dấu hay setup |
| W07 | Created xong nhưng Stop, mất Space hoặc đổi tài khoản | Ghi nhận tác động đã xảy ra. Chặn attach và setup |
| W08 | Ghi được cwd nhưng lỗi ghi branch | Đối chiếu cả hai và binding. Không tự tạo checkout khác |
| W09 | Gắn chat xong, chưa ghi Attached | Đối chiếu rồi hoàn tất ghi nếu đúng checkout và scope |
| W10 | Ghi Launching lỗi hoặc crash quanh lúc launch | Chưa ghi bền thì không launch. Nếu có thể đã launch thì Unknown, không tự chạy lại |
| W11 | Script lỗi, mất kết quả hoặc Stop sau launch | Phân biệt Failed với Unknown. Không dùng trạng thái terminal thay kết quả |
| W12 | Xác nhận chỉ attach rồi mất phản hồi | Cùng actionId trả receipt, kể cả khi version đã tăng. Không chạy setup |
| W13 | Đổi action cùng ID, hoặc dùng observation cũ cho ID mới | Conflict hoặc StaleResolution, không có tác động mới |
| W14 | Hủy sau khi chấp nhận hành động, trước tác động kế | Receipt lịch sử còn nguyên. Không dùng nó để vượt lệnh hủy |
| W15 | Crash giữa Removing và Removed | Chỉ ghi Removed khi quan sát đủ. Nếu còn tồn tại, không tự gỡ lần nữa |
| W16 | Abandoned hoặc Removed, compact và restart | Retry cũ trả Gone. Không mất fingerprint và action receipt |
| W17 | File hỏng, lỗi ghi dấu fault hoặc schema mới | Không ghi đè, không khởi tạo kho rỗng sai. Thử restart nhiều lần |
| W18 | Máy offline, quyền đọc mất hoặc Git timeout | Unobserved. Không suy ra Missing, không cleanup |
| W19 | Xóa rồi tạo lại cùng đường dẫn và SHA | Kiểm tra đối tượng hiện tại. Không xóa theo ID cũ khi chưa xác minh |
| W20 | Checkout sạch nhưng có commit duy nhất, stash hoặc file ignored | Từ chối dọn khi chưa bảo đảm giữ dữ liệu hoặc còn người dùng chung |

## Chỗ cần thực nghiệm trên hệ thống thật

Khảo sát trước trên một repo tạm với Git 2.50.1 và macOS APFS ghi nhận việc tạo lại worktree cùng đường dẫn có thể tái sử dụng git-dir. Marker cũ mất, inode và thời điểm tạo thay đổi. Xóa thư mục trực tiếp còn để lại nhánh và mục prunable. Đây là quan sát lịch sử trên một cấu hình. Không dùng tên nhánh, path hay inode riêng lẻ làm bằng chứng sở hữu.

- Dùng repo tạm để kiểm tra Git bị ngắt giữa tạo nhánh và checkout, trường hợp repo bare, Windows tạo hai bước và tiến trình con còn chạy qua restart. Thử move, repair, lock và prune để đánh giá độ tin cậy của marker.
- Kiểm tra thứ tự ghi, rename, đồng bộ thư mục và phục hồi sau lỗi trên macOS, Linux và Windows. Tách lỗi tiến trình khỏi mất điện.
- Thử tín hiệu kết thúc setup trên bash, zsh, fish và shell Windows khi script thành công, trả lỗi, thoát shell hoặc để shell mở. Cần chốt chính sách Stop sau launch và khả năng chạy khi setup lỗi.
- Xác định nguồn hủy bền, khoảng chờ Missing, quota và cách chuyển đổi client cũ. Kiểm tra đúng quyền khi account hoặc Space đổi trong lúc thao tác. Không bật tự xóa khóa retry dựa vào TTL command.

Điểm bắt đầu trong repo gồm [test checkout membership](../../../../crates/engine/src/repos.rs#L3526), [post-checkout hook lỗi](../../../../crates/engine/tests/delegation.rs#L1015), [reuse checkout không có marker](../../../../crates/engine/tests/delegation.rs#L1118) và [archive so với delete](../../../../crates/engine/tests/delegation.rs#L1142). Các test hiện hữu không chứng minh toàn bộ W01–W20.
