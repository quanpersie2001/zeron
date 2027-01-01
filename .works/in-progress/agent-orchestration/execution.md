# Thực thi bền vững trên nhiều máy

[Kiến trúc](architecture.md) · [Phục hồi](delegation/recovery.md) · [Chọn checkout](environment/placement.md) · [Các quyết định](decisions.md)

**Đã thống nhất ngày 01/01/2027.** Zeron cần cả Durable Orchestration và Distributed Agent Execution. Một người dùng có nhiều máy cần giao việc đúng nơi, biết việc nào còn đang chạy và có thể thử lại sau lỗi mà không vô tình tạo thêm việc.

**Đề xuất để thảo luận.** Các trạng thái, cách giữ chỗ, thuật toán chọn máy và cách chuyển code bên dưới chưa được triển khai hoặc chốt thành API. Assignment là đơn vị thực thi. Mọi ví dụ đều chạy được về mặt thiết kế khi không gắn Task.

## Giao việc và chuyển chat

Các bước dưới đây mô tả Assignment. [Teleport](teleport.md) dùng chung kiểm tra thiết bị, chuẩn bị checkout, chuyển code và phục hồi thao tác. Khi Teleport, quyền chạy chat đi sang máy đích. Kết quả tiếp theo nằm trong chính chat đó. Không áp quy tắc tự trả nhánh về máy giao như một child từ xa.

## Tình huống dẫn đường

MacBook P giao A kiểm tra iOS trên Mac Studio và B chạy integration test trên Linux. Linux L1 và L2 đều đủ cấu hình. L1 nhận B rồi mạng đứt trước khi P nhận phản hồi. P ngủ, sau đó mở lại và người dùng bấm Retry.

| P biết gì sau khi mở lại? | Hành động an toàn |
|---|---|
| L1 chưa nhận lệnh và P chưa gửi | Tiếp tục lệnh đã lưu. Có thể chọn lại máy nếu người dùng chọn auto |
| Đã gửi, chưa biết L1 nhận chưa | Hỏi lại L1 theo ID. Giữ trạng thái chưa xác định kể cả khi L2 đang trống |
| L1 trả về ID child đang chạy | Nối lại theo dõi child đó. Không gửi thêm prompt |
| L1 đã xong, chưa chuyển được báo cáo | Chỉ chuyển lại báo cáo |
| Báo cáo đã đến, nhánh kết quả chưa về | Chỉ tiếp tục chuyển thay đổi |
| Người dùng đã yêu cầu dừng khi offline | Đối chiếu và gửi yêu cầu dừng đúng lượt. Không để retry cũ khởi động lại |

A vẫn độc lập với B. Không chạy lại cả batch vì một phần tử mất phản hồi. Không tự khởi chạy B trên L2 trừ khi có căn cứ bền vững rằng L1 không còn có thể chạy lệnh cũ. Máy im lặng, mất heartbeat hoặc hết thời gian chờ đều chưa đủ căn cứ.

## Ai chịu trách nhiệm ở từng bước?

| Thành phần | Quyết định | Trạng thái cần truy lại |
|---|---|---|
| Engine máy giao | Nhận yêu cầu, quản lý Assignment, theo dõi việc gửi và hủy | Caller, khóa retry, yêu cầu gốc, máy đã chọn, các ID liên quan |
| Scheduler | Khi nào đủ điều kiện chạy theo giới hạn chat và máy? | Lý do chờ, thứ tự, yêu cầu hủy |
| Placement | Máy nào đáp ứng yêu cầu và có thể nhận việc? | Đích tường minh hoặc điều kiện auto, lý do chọn và loại |
| Engine máy nhận | Xác thực lại, giữ chỗ và thực thi đúng một yêu cầu logic trong phạm vi chống trùng | Quyết định nhận, chỗ đã giữ, child, message, kết quả hoặc lỗi |
| Environment | Checkout nào được phép dùng? | Binding, mức sẵn sàng và [reservation worktree](environment/worktree.md) nếu tạo mới |
| Workspace transfer | Đưa đúng code sang máy nhận và trả thay đổi về đâu? | Bản đầu vào, phần đã chuyển, kết quả và nơi lưu |
| Supervisor | Khi nào báo về parent, báo gì và còn nợ lần chuyển nào? | [Delivery ID và xác nhận](delegation/delivery.md) |

Hàng đợi chạy Assignment khác [queue tin nhắn](messaging/queue.md) trong một chat. Scheduler ở đây giải quyết giới hạn tài nguyên. Đặt lịch định kỳ, Board và giao việc nhiều tầng vẫn ngoài phạm vi.

## Ghi quyết định trước khi chạy

Đề xuất thử với một đường duy nhất là gửi một Assignment đến máy đích. Tận dụng DelegatedTask, command ledger và run journal hiện có. Chỉ thêm dữ liệu mà các nguồn đó chưa giữ được sau restart.

1. **Nhận.** Máy giao kiểm tra caller và khóa retry của từng phần tử. Tạo ID logic bền trước khi gọi máy khác. Khi caller gửi lại cùng khóa, trả tiến độ cũ. Cùng khóa nhưng khác ý định trả conflict. Hai prompt giống nhau có thể là hai yêu cầu độc lập.
2. **Quyết định.** Dựa trên trạng thái hiện tại, tính thay đổi và thao tác phải làm tiếp. Ghi cả hai trong một lần commit cục bộ. Ví dụ lưu máy đã chọn và lệnh gửi còn chờ. Nếu ghi lỗi, không báo đã nhận và không gửi.
3. **Thực thi.** Worker lấy lệnh đã commit rồi gọi máy đích. Không giữ transaction trong lúc chờ mạng, chạy Git hoặc gọi provider. Đích kiểm tra quyền, nhận diện lần gửi trùng và giữ chỗ trước khi tạo child.
4. **Ghi kết quả.** Mỗi bước trả trạng thái và ID đã cấp. Nếu chat đã tạo nhưng gửi prompt lỗi, retry tiếp từ chat đó. Giữ riêng bước chưa rõ đã diễn ra với bước chắc chắn chưa làm.
5. **Phục hồi.** Sau restart, đọc các lệnh đang dở và đối chiếu với dữ liệu đích trước khi thực hiện tiếp. Nếu không xác định được, hiển thị lý do và cho phép kiểm tra lại. Không phát lại lệnh tùy ý bên trong provider.

Transactional outbox là một phương án lưu thao tác còn chờ cùng thay đổi trạng thái. Cần so sánh mở rộng kho hiện có với bảng SQLite riêng bằng cùng các ca ngắt ở dưới. Nếu giữ hai kho, phải chỉ ra phép đối chiếu nào phát hiện và sửa được tình huống chỉ một bên ghi thành công. Chưa có cơ sở tuyên bố một giao dịch bao trùm hai máy.

**Phân biệt Retry và Run again.** Retry giữ danh tính và tiếp tục phần thiếu. Run again là ý định mới có ID mới. Nếu lần cũ chưa rõ kết quả, cảnh báo nguy cơ chạy song song trước khi người dùng chọn chạy mới.

## Chọn máy và giữ chỗ

Đề xuất ban đầu giữ mặc định hiện tại. Người dùng có thể chỉ định máy hoặc chủ động chọn auto. Nếu chỉ định L1, không âm thầm chuyển sang L2. Với auto, chỉ xét thiết bị được phép nhận việc và dữ liệu của project.

1. Lọc theo khả năng kết nối, quyền, project, hệ điều hành, provider, model và cách chuẩn bị checkout. Chạy iOS còn cần đúng toolchain. Có macOS chưa đủ để kết luận có Xcode phù hợp.
2. Phân biệt **không máy nào phù hợp** với **có máy phù hợp nhưng hết chỗ** và **chưa đọc được trạng thái máy**. Trả điều kiện thiếu, xếp chờ hoặc đối chiếu lại tương ứng.
3. Khởi đầu với giới hạn rõ ràng theo parent và thiết bị. Máy nhận kiểm tra nguyên tử số đang chạy cộng số đã giữ chỗ, tránh đếm hai lần khi chuyển sang running. Hai parent cùng thấy slot cuối thì chỉ một bên nhận được chỗ.
4. Khi chỗ trống, xét việc chờ lâu nhất mà máy đó thực hiện được. Một việc cần macOS đang chờ không nên giữ Linux rảnh. Kiểm tra lại quyền và yêu cầu hủy trước khi chạy.
5. Chỉ dùng tải CPU, RAM và độ mới của dữ liệu để xếp hạng sau khi đo. [DeviceStats](../../../crates/engine/src/device_stats.rs) có thông tin OS, bộ nhớ và cấu hình CPU. Cần kiểm chứng riêng nguồn số liệu tải CPU theo thời gian trên từng hệ điều hành.

Chỗ giữ chưa launch và lượt đã chạy cần cách thu hồi khác nhau. Khi hết hạn giữ chỗ, máy nhận phải từ chối lệnh launch đến muộn mang định danh cũ trước khi cấp lại. Nếu tiến trình đã chạy, mất kết nối với máy giao không tự giải phóng chỗ.

## Chuyển workspace

Thử theo thứ tự từ ít tác động nhất. Trước tiên dùng commit đã tồn tại trên cả hai máy, kiểm tra repo và commit ở máy đích. Nếu cần thay đổi chưa commit, cho biết rõ phần nào chưa chuyển. Không chạy trên bản cũ rồi báo đã kiểm tra bản mới.

Khi cần chuyển code, cân nhắc gói Git theo phần còn thiếu. Xác định file được gửi, kích thước, dữ liệu nhạy cảm, quyền đích và chính sách với untracked, ignored, submodule và repo ngoài Git. Nếu chưa hỗ trợ thì báo rõ trước khi chạy. Đích chuẩn bị checkout riêng và xác nhận nội dung nhận được.

Khi trả về, phân biệt không có thay đổi, đang chuyển, chuyển lỗi và đã nhận. Đưa thay đổi vào nhánh riêng hoặc vị trí cách ly để xem trước. Không ghi đè working tree đang dùng, tự merge hay tự push. Nếu máy giao ngủ, máy nhận cần giữ đủ dữ liệu để tiếp tục trả kết quả khi kết nối lại. Thời hạn giữ và xử lý khi đầy đĩa còn mở.

## Các ca cần chứng minh trước khi bật tự động

| ID | Điểm ngắt | Tiêu chí |
|---|---|---|
| X01 | P crash sau commit nhưng trước gửi | Yêu cầu còn tìm được, chỉ một child hữu hiệu sau phục hồi |
| X02 | L1 đã tạo child, P mất phản hồi rồi restart | Retry nối lại đúng child, không tạo thêm ở L2 |
| X03 | Hai máy giao tranh slot cuối | Không vượt giới hạn, bên chờ tiếp tục khi có chỗ |
| X04 | Việc macOS đứng đầu, chỉ Linux rảnh | Việc Linux đủ điều kiện vẫn chạy |
| X05 | P ngủ khi L1 đã xong | P nhận đúng báo cáo sau khi thức, không chạy lại việc |
| X06 | Dừng lúc offline rồi lệnh cũ đến muộn | Không hồi sinh việc bị hủy sau khi đích đã ghi nhận hủy |
| X07 | Đích thiếu code hoặc quyền vừa bị thu hồi | Không chạy sai bản, không chuyển dữ liệu ngoài phạm vi |
| X08 | Báo cáo đã về nhưng chuyển code bị gián đoạn | Chỉ thử lại bước chuyển, không đè thay đổi tại máy giao |

Các ca trên là tiêu chí thiết kế, chưa chạy. Ghi số child, số prompt thực sự được xử lý, số lần tạo checkout, số báo cáo và số lần nhập thay đổi riêng biệt. Một dòng trạng thái trên UI không chứng minh toàn bộ chuỗi.
