# Worktree do Zeron tạo · phục hồi và retry

[Chọn nơi chạy](placement.md) · [Ca kiểm chứng](verification.md)

## Code hiện có tại a4cea49a6

- [allocate_worktree](../../../../crates/engine/src/repos.rs#L1281) kiểm tra metadata repo, resolve base ra commit, chọn tên, giữ thư mục và tạo nhánh. Windows có đường tạo hai bước. Việc tạo thư mục đã thay đổi đĩa trước khi Git hoàn tất.
- [Chọn checkout hiện có](../../../../crates/engine/src/doc_host.rs#L7776) đối chiếu linked worktree với Git common dir. Child được giao có đường dùng lại checkout chưa có dấu của chính nó. Được phép chạy không đồng nghĩa có quyền xóa.
- [materialize_worktree](../../../../crates/engine/src/doc_host.rs#L7814) cập nhật cwd và branch rồi thử ghi chat ID vào `zeron-chat` cạnh HEAD. Có đường trả CheckoutRetained. Lỗi ghi dấu được log, không tự ngăn chạy. Dấu này không thay thế bản ghi yêu cầu trước khi tạo.
- [cleanup_deleted_child_worktree](../../../../crates/engine/src/repos.rs#L1556) có thể dọn khi xóa child. Kiểm tra vị trí, đăng ký Git, dấu đúng chủ, Git không bận, index, thay đổi kể cả ignored, nhánh zeron/, HEAD còn được ref khác giữ và checkout không dùng chung. Phân biệt với [delete_worktree](../../../../crates/engine/src/repos.rs#L1594) là đường xóa cưỡng bức riêng. Xem [test archive và delete](../../../../crates/engine/tests/delegation.rs#L1142).

## Chính sách đã chọn cho đường new-worktree mới

Phần dưới giữ quyết định từ đợt thiết kế trước. Đó là hợp đồng cho dịch vụ nội bộ đề xuất. Chưa áp dụng ngược lên RunRequest.worktree hay RPC CreateWorktree cũ. Trước khi nối vào runtime, quyết định rõ chat thuộc đường nào để cleanup hiện có không đi vòng qua chính sách mới.

- Ghi danh tính yêu cầu bền vững trước khi tạo. Cùng yêu cầu có thể được phát lại với command ID và thời gian khác.
- Khi crash để lại một worktree hoàn chỉnh nhưng thiếu bằng chứng Zeron đã tạo, chỉ người dùng được chọn dùng hoặc bỏ liên kết. Không tự nhận sở hữu.
- Xác nhận dùng checkout không cho phép mặc nhiên chạy setup hay xóa. Hủy, bỏ liên kết, xóa chat và dọn filesystem là các hành động riêng.
- Không tự dọn worktree hay tự hết hạn khóa retry cho đường mới. Thiếu quota thì từ chối yêu cầu mới. Đừng xóa dữ liệu chống trùng để nhường chỗ.

## Khóa và dữ liệu cần lưu

| Nhóm | Dữ liệu tối thiểu |
|---|---|
| Danh tính | schemaVersion, reservationId do engine cấp, recordVersion, deviceId, owner gồm scope, orgId, userId |
| Chống trùng | operationKind, logicalKey, fingerprintVersion, fingerprint, đầu vào chuẩn hóa, firstSeenAt |
| Ý định đã cố định | Repo và Space tham chiếu, baseRef, baseSha, plannedPath, plannedBranch, chat đích |
| Tác động | phase, createAttemptId, checkoutKey và gitDir khi đã gắn, provenance, incarnation, cancellation intent |
| Setup | required, action và version, attemptId, trạng thái khởi chạy và kết quả riêng |
| Phục hồi | ID hành động, fingerprint, receipt, quyền tiếp tục đã xác nhận, quan sát cuối, thời điểm missing, xác nhận cleanup |

Owner ở đây là phạm vi tài khoản trên máy. Không liên quan đến vai trò của chat trong Task. Engine suy ra owner từ phiên thực. Profile khác chỉ thấy tài nguyên bận, không được xem nội dung, nhận quyền hoặc dọn record. Khi deviceId không khớp, giữ nguyên record và không tiếp tục thao tác.

Khóa duy nhất là `(owner, operationKind, logicalKey)`. Run dùng `(chatId, requestMessageId)`. Adapter khác cần khóa bền do caller cung cấp. Không dùng commandId, issuedAt hoặc TTL có thể đổi khi phát lại.

`create-input-v1` dùng mã hóa UTF-8 có cấu trúc, thứ tự cố định của version, operation_kind, repo_request_path, space_id và requested_base_ref. Quy ước duy nhất cho trường vắng. Giữ nguyên cách viết absolute path của máy đích trong fingerprint. Với cùng khóa, đổi alias của path vẫn là Conflict. Tách bước kiểm tra và canonicalize đường dẫn thật khỏi bước nhận dạng request. Tra khóa trước khi resolve lại Git. HEAD đổi không làm đổi payload. Chỉ resolve baseSha lần đầu và lưu vào intent. Không hiểu version thì giữ dữ liệu ở chế độ chỉ đọc và trả Unsupported.

## Trình tự thực thi

1. Engine đích hoàn tất đối chiếu khi boot. Công bố ánh xạ khóa → reservation một cách nguyên tử trước khi await. Mỗi reservation có một tác nhân thực thi. Retry trùng nhận InProgress, Recovering hoặc trạng thái đã ghi. Cùng khóa khác payload trả Conflict.
2. Kiểm tra quyền, quota và repo. Hai reservation khác khóa cũng phải tránh trùng tên nhánh và đường dẫn. Nếu một tiến trình khác đã chiếm chỗ sau khi lưu kế hoạch, giữ nguyên kế hoạch và trả trạng thái cần đối chiếu. Lập kế hoạch tên và đường dẫn. Ghi bền Reserved rồi Creating kèm attempt ID **trước thao tác thay đổi filesystem đầu tiên**. Tách phần lập kế hoạch khỏi allocate_worktree hiện có. Không để bước giữ thư mục xảy ra trước mốc ghi.
3. Kiểm lại xung đột tên, path, nhánh và metadata dưới cùng khóa điều phối. Không ghi đè đối tượng có sẵn. Chạy Git với baseSha đã chốt. Chỉ kết quả thành công do chính thao tác đang giữ khóa quan sát mới đủ để ghi Direct. Ghi Created cùng binding trước khi sửa chat. Nếu ghi lỗi thì giữ checkout và báo rõ.
4. Ghi nhận tác động đã bắt đầu kể cả khi Stop vừa đến. Trước attach và trước setup, kiểm lại profile, chat, Space, quyền, binding, lệnh hủy và phạm vi xác nhận. Dừng ở bước đã ghi nếu một điều kiện sai. Stamp cwd và branch phải kiểm tra kết quả từng lần ghi. Chỉ ghi Attached khi đã đối chiếu thành công.
5. Nếu có quyền chạy setup, ghi bền Launching với ID riêng trước khi khởi động. Ghi Launched sau bàn giao. Chuyển giám sát sang attempt đó và nhả khóa thao tác, tránh giữ khóa tới lúc shell đóng. Kết quả bền chỉ nhận từ tín hiệu đúng attempt. Unknown không được tự chạy lại.
6. Cleanup theo yêu cầu người dùng cần kiểm tra lại đúng checkout và các ràng buộc dữ liệu. Ghi Removing trước khi gỡ. Ghi Removed sau khi xác nhận đã gỡ. Không xóa nhánh theo tên phỏng đoán. Giữ dấu kết thúc để retry cũ trả Gone.

## Phục hồi khi không rõ nguồn gốc

Khi boot thấy Creating, xác định không còn tiến trình tạo nào có thể tiếp tục trước khi quan sát. Nếu chưa xác định được, giữ Recovering. Chỉ khi kiểm tra đầy đủ path, branch và Git admin cho thấy chưa có tác động thì mới quay về Reserved. Có một phần thì trả Partial. Lỗi đọc trả ObservationUnavailable. Có checkout hoàn chỉnh mà thiếu bằng chứng thì trả Ambiguous, chờ lựa chọn người dùng.

**Dùng worktree này.** Gửi reservationId, expectedVersion, observationRef, actionId, chat đích, allowAttach, allowSetup và setupRefVersion. Dùng chung không gian khóa `(owner, reservationId, actionId)` cho cả dùng và bỏ. Fingerprint gồm loại hành động và các trường xác nhận. Sau khi xác thực người dùng và quyền đọc, tra hành động cũ trước khi kiểm tra expectedVersion mới. Cùng ID khác payload trả Conflict. Hành động mới có mốc cũ trả StaleResolution.

Ghi receipt, version mới, binding UserClaimed và phạm vi tiếp tục trong cùng một lần ghi bền trước tác động. Khi mất phản hồi, trả receipt cũ hoặc InProgress. Receipt chỉ chứng minh hành động đã được ghi nhận. Recovery tiếp tục trong phạm vi đã cấp và kiểm lại quyền hiện tại. Attach-only vẫn là attach-only sau restart. Cần hành động mới nếu muốn setup hoặc khi script đổi phiên bản.

**Bỏ reservation.** Đánh dấu Abandoned, không đụng file hoặc nhánh. Giữ khóa, fingerprint và version, reservationId, disposition và receipt tối thiểu của các hành động cả sau compact. Không dùng thời gian thấy lần đầu, xóa chat hoặc command hết hạn làm bằng chứng yêu cầu sẽ không phát lại.

## Quan sát và khả năng chạy

- Nguồn gốc là Direct, UserClaimed hoặc Unproven. Tính liên tục của đối tượng là Verified, Unknown hoặc Mismatch. Marker có thể giúp nhận ra đối tượng đã bị thay thế, không cấp quyền và không bảo vệ trước tiến trình cùng tài khoản hệ điều hành.
- Không tự attach, setup hoặc xóa khi Unproven hay Mismatch. Với Direct hoặc UserClaimed nhưng Unknown, chỉ tiếp tục attach hoặc setup đúng phạm vi đã cho phép. Chặn cleanup khi chưa xác minh được đúng đối tượng.
- Ready yêu cầu Attached, nguồn gốc hợp lệ, quan sát Present, không Mismatch và setup NotRequired hoặc Succeeded. [Khởi chạy setup](../../../../crates/engine/src/project_actions.rs#L296) trong terminal chưa chứng minh script thành công. Không dùng việc shell còn sống hay đã thoát thay mã kết quả script.
- Khả năng chạy còn phụ thuộc quyền hiện tại và chính sách khi setup chưa xong hoặc thất bại. Thiết bị offline là Unreachable. Chỉ ghi Missing sau quan sát Absent đầy đủ lặp lại qua khoảng chờ. Không dọn trong lúc đối chiếu boot.

## Kho lưu đề xuất và giới hạn bảo đảm

Một store cục bộ theo thiết bị, do engine giữ instance lock ghi. Lựa chọn ban đầu là file JSON có schema version ở device root để quan sát cả reservation từ profile trước. DocsStore có phạm vi profile, registry đồng bộ theo trường chưa đủ để giữ độc quyền thao tác Git. Việc chọn store này độc lập với nơi lưu Task.

Dùng bản sao trạng thái, ghi tệp tạm, đồng bộ dữ liệu, thay tệp và đồng bộ thư mục trước khi công bố thành công. Mutex store chỉ bao đoạn cập nhật, không giữ qua await. Đề xuất dùng dấu initialized và fault. Khi đã khởi tạo mà mất file hoặc không đọc được thì ngừng ghi. Lưu fault bền trước khi cách ly file hỏng. Lần boot sau không được hiểu là kho mới. Phiên bản cao hơn thì giữ nguyên, không cách ly như dữ liệu hỏng. Binary cũ có thể bỏ qua toàn bộ record, cần kiểm tra downgrade trước rollout.

Bảo đảm chống trùng chỉ có hiệu lực khi store và identity còn nguyên. Chưa chứng minh thứ tự fsync, khởi tạo, cách ly sau lỗi và khả năng chịu mất điện trên mọi OS. Xem [các điểm cần thử trước tích hợp](verification.md).
