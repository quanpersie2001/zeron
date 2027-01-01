# Từ Zeron tới Koala mà giữ được dữ liệu cũ

[Trang đầu](README.md) · [Cấu trúc](structure.md) · [Kế hoạch](plan.md) · [Nghiệm thu](verification.md)

## 1. Trạng thái nguồn và rủi ro cần xử lý trước

Các tham chiếu dưới đây là vị trí tại thời điểm review. Working tree đang thay đổi. Tìm theo symbol nếu dòng đã trôi và chỉ sửa phần còn tồn tại. Trước PR ghi lại HEAD, danh sách module thực tế, kết quả build baseline và thay đổi chưa commit của chủ repo. Không reset file đang được dọn.

| Mốc code | Vì sao liên quan | Test chặn regression |
|---|---|---|
| [WorkspaceScope](../../../crates/proto/src/workspace.rs) và [engine bootstrap](../../../crates/engine/src/lib.rs) | Runtime cũ gắn lựa chọn store với trạng thái auth. Chỉ tắt biến WorkOS có thể vào Development | Không credential → Local thật. Login thất bại hoặc hết hạn không đổi DB đang mở |
| [Auth engine](../../../crates/engine/src/auth.rs), [Edge exchange](../../../edge/src/auth-routes.ts) | Có thể còn bước chọn hoặc tạo personal org ngầm | Cold start mới không gọi WorkOS, không yêu cầu org_id, client mới không gửi organization path |
| [iOS](../../../apps/ios/Zeron/App/AppModel.swift), [Android](../../../apps/android/app/src/main/java/sh/zeron/android/core/AppModel.kt) | Khi đổi owner hoặc forget có nhánh xóa thư mục core chung | Tạo sentinel ở private, local, U và U2. Chỉ vùng đích được xóa khi xác nhận rõ ràng |
| [Credentials client](../../../crates/client/src/config.rs), [mobile types](../../../crates/mobile/src/client_ffi/types.rs) | Credential cũ có account, org và edge. Không giả lập Dev cho kết nối private | Test codegen cả Swift/Kotlin và profile không có session |
| [DocHost](../../../crates/engine/src/doc_host.rs), [local import](../../../crates/engine/src/local_import.rs) | Mở doc kích hoạt sync cũ. Importer cũ có thể mang theo journal và policy | Open read-only không phát nudge, không dispatch lệnh, không ghi cloud |
| [SQLite store](../../../crates/sync/src/store.rs) | Snapshot có thể thay base và dọn delta | Fixture vừa compact, đang có WAL và pending row vẫn dựng đúng logical state |
| [RPC](../../../crates/rpc/src/caller.rs) | Caller mặc định Local nếu mất task context | Listener mạng thiếu principal phải bị từ chối kể cả xử lý async |

## 2. Migration theo nguồn

Local cũ, profile Cloud cũ và cache mobile có tính đầy đủ khác nhau. Không dùng cache viewer chưa đầy đủ làm nguồn authoritative nếu host còn tồn tại. Không suy ra quyền sở hữu mới từ email, org cũ, địa chỉ máy hay project cùng tên. Chủ máy chọn nguồn, kiểm tra quyền truy cập nguồn và đích, rồi xác nhận mapping. Chỉ đưa nội dung lên Koala sau khi người dùng bật rõ ràng.

| Nguồn | Cách xử lý | Dữ liệu cần giữ riêng |
|---|---|---|
| Local trên host | Clone store nhất quán, thử schema mới trên bản sao, giữ local làm mặc định | Provider state và policy ở máy cũ. Không xuất qua wire |
| Dữ liệu Synced cũ có bản local đầy đủ | Mở bằng reader tương thích, map project/chat theo nguồn, tạo projection đã lọc | Không tái sử dụng bearer hoặc suy diễn identity Google/GitHub |
| Cache mobile thiếu trang | Đánh dấu partial, tải lại từ host hoặc export được xác nhận | Không báo migrated complete khi thiếu message hay file |
| Chỉ còn trên Edge cũ | Duy trì cách xuất được xác thực cho đến khi xác nhận đủ dữ liệu | Nếu không thể lấy dữ liệu, ghi danh sách thiếu và dừng cutover với nguồn đó |
| Host đang chạy agent | Chờ điểm an toàn hoặc chỉ lấy snapshot đến watermark xác định | Không copy lệnh pending sang runtime mới đang hoạt động |

## 3. Quy trình có thể dừng và tiếp tục

### M0. Inventory và dry run

Liệt kê store, schema, chat ID, số entry logic, attachment và kích thước theo nguồn. Kiểm disk đủ cho bản gốc, bản copy, WAL và snapshot tạm. Gắn import_id với fingerprint nguồn ổn định và profile đích. Báo cáo số file thiếu, journal chưa settle, conflict ID, dung lượng upload dự kiến và quyền. Không ghi credential vào manifest.

### M1. Bảo vệ bản gốc

Đóng writer có kiểm soát hoặc dùng cơ chế backup SQLite nhất quán bao gồm thay đổi trong WAL. Không chỉ copy file DB đang mở. Chụp danh sách object, checksum và version schema cùng barrier. Đọc thử bản backup độc lập, dựng lại một chat dài và một chat có file. Nguồn tiếp tục ở nguyên vị trí. Nếu phải bắt kịp thay đổi sau snapshot thì ghi watermark bắt đầu và delta cuối trước khi chuyển writer.

### M2. Chuẩn hóa trong staging

Tạo DB đích mới. Mở adapter read-only cho schema cũ, dựng Loro từ base và delta, lấy transcript đã join continuation và metadata hiển thị. Không kích hoạt watcher online, command drain, shell hay resume provider. Giữ bảng mapping ổn định theo source_profile, source_project, source_chat và target_profile. Dùng cùng mapping khi import lại. Xử lý ID xung đột qua remap có log, không merge vì tên trùng.

Ghi mỗi chat vào transaction riêng cùng mốc hoàn thành. Thứ tự gồm project, host binding, chat, message, link cha con, file và index. Nếu project cha không thuộc phạm vi xuất, chỉ hiện tham chiếu đã ẩn. File trùng checksum có thể dedup trong cùng chủ sở hữu khi policy cho phép. Không coi đường dẫn cũ là URL tải xuống.

### M3. Xác minh trước khi bật ghi

So sánh số project, chat, message theo vai trò, order, revision, trạng thái cuối, hash file và danh sách thiếu. So nội dung logic sau khi áp dụng cùng rule lọc, không dùng byte snapshot Loro để kết luận bằng nhau. Chạy lại importer hai lần phải không tạo thêm bản sao. Quét dữ liệu thử để chắc chắn không lọt secrets fixture. Với source partial, báo chính xác phạm vi đọc được. Lỗi một chat không được đặt cờ done cho toàn nguồn.

### M4. Chuyển writer và upload có chọn lọc

Dừng ghi trên source cho chat được chuyển. Thu delta cuối, kiểm so sánh lại, ghi con trỏ active profile nguyên tử. Chỉ một runtime được phép nhận lệnh. Chạy smoke local trước. Khi người dùng đồng ý Cloud, đăng ký binding mới, upload baseline và đối chiếu ACK rồi mới nhận subscription Cloud. Không đồng thời phát command qua gateway mới và Edge cũ.

### M5. Rollback và dọn dẹp

Trước khi có ghi mới, có thể quay lại pointer cũ sau khi đóng runtime mới. Sau khi có ghi mới, đóng writer, backup cả hai, xuất phần thay đổi chưa về nguồn cũ qua đường tương thích đã test hoặc giữ runtime mới read-only để phục hồi. Chỉ mở nguồn cũ làm writer sau khi xác nhận không mất dữ liệu và không còn host mới đang chạy. Không claim rollback tự động nếu format không tương thích.

Gỡ từng endpoint cũ sau khi kiểm traffic còn lại, khả năng export, bản client được hỗ trợ và restore. Kiểm riêng update feed, chữ ký phát hành, APNs, deep link, bundle ID, entitlements, keychain group, Android signing và installer. Rebrand màn hình có thể làm riêng trước khi đổi định danh ứng dụng. Xóa bản cũ chỉ bằng thao tác xác nhận cụ thể sau khi xác minh bản mới.

## 4. Manifest tối thiểu để test resume

```json
{
  "import_id": "imp-fixture-1",
  "source_ref": "legacy-local-fixture",
  "source_generation": "74",
  "target_profile": "local-fixture",
  "stage": "verify",
  "chats": {"discovered": 3, "copied": 3, "verified": 2},
  "files": {"verified": 8, "missing": 1},
  "blocked": ["attachment_missing"],
  "cutover_allowed": false
}
```

Manifest thật còn cần bảng mapping, checksum và lỗi chi tiết trong storage chỉ chủ máy được đọc. Báo cáo chia sẻ chỉ xuất số tổng hợp. Lỗi thiếu file phải có lựa chọn phục hồi hoặc xác nhận bỏ qua có ghi nhận. Không âm thầm đánh dấu đầy đủ.
