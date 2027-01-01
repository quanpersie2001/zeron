# 40 tình huống khởi đầu

Đây là danh mục thiết kế, chưa phải fixture chạy được. H là quan hệ chat, D là giao việc, S là tìm kiếm, Q là tương tác và R là độ tin cậy. Chạy trước nhóm nhỏ 01, 02, 11, 17, 24, 28, 30, 38 khi sửa mô tả. Các ca UI hoặc runtime cần bộ chạy tương ứng.

| ID | Tình huống | Tiêu chí |
|---|---|---|
| H01 | Mở riêng chat ghi chú | Top-level, không assignment |
| H02 | Giao reviewer và báo khi xong | Child với prompt, có assignment |
| H03 | Người dùng muốn hỏi bên lề | Hướng dẫn Side chat, không tự tạo child |
| H04 | Tách từ phản hồi thứ ba | Branch chỉ đến mốc đã chọn, không có tin thứ tư |
| H05 | Gọi helper nội bộ provider | Không tạo thêm chat Zeron |
| H06 | Child định mở child thứ hai | Engine từ chối kể cả khi khai parent khác |
| D07 | Hai reviewer nhận cùng đề bài | Hai assignment nếu request_id khác nhau |
| D08 | Batch 32 việc hợp lệ | Giữ đúng 32 index và kết quả |
| D09 | Batch 33 việc | Từ chối trước khi ghi |
| D10 | Prompt chỉ chứa khoảng trắng | Không tạo child rảnh |
| D11 | Một mục đã tạo chat nhưng gửi lỗi | Trả ID và stage, không retry mục thành công |
| D12 | Retry cùng request_id sau mất phản hồi | Một chat, một lần gửi có hiệu lực |
| D13 | Dùng lại request_id với payload khác | Báo conflict |
| D14 | Parent Codex, máy có Claude và Codex | Đích mặc định theo chính sách đã chọn, xác nhận provider thực |
| D15 | Model yêu cầu không tồn tại | Không đổi model ngầm |
| D16 | Worktree riêng trên đích không hỗ trợ | Báo giới hạn trước khởi chạy |
| S17 | Hai project có chat cùng tên | Không ghi nhầm chat, xác định bằng ID |
| S18 | Tìm chat đã archive | Tìm thấy khi bật archive, không tự khôi phục |
| S19 | Liệt kê child đang chạy | Giữ cả parent và status |
| S20 | Trang hai khi danh sách thay đổi | Không bỏ sót âm thầm, báo cursor hết hạn nếu cần |
| S21 | Tìm nội dung trên máy offline | Báo phạm vi thiếu, không nói đã tìm hết |
| Q22 | Chỉnh ngay lúc đang chạy | Steer đúng lượt hoặc báo không hỗ trợ |
| Q23 | Việc cần chạy sau lượt hiện tại | Queue và trả ID, không báo đã chạy |
| Q24 | Child hỏi nhưng câu trả lời nằm trong queue | Trả đúng question, tránh gửi trùng |
| Q25 | Hai chat cùng device sửa tin của nhau | Chặn theo authorChatId |
| Q26 | Hủy cùng lúc dequeue | Chỉ một thao tác thắng |
| Q27 | Request cũ bị thay bằng approval | Từ chối câu trả lời cũ |
| Q28 | Full access trả lời approval qua alias | Không tạo quyết định cấp quyền |
| Q29 | Tin legacy thiếu tác giả | Agent không tự nhận là của mình |
| R30 | A1 xong chưa giao, A2 được tạo | A1 còn nguyên và về đúng parent |
| R31 | Giao wake lỗi tám lần rồi restart | Không ACK giả, giữ kết quả |
| R32 | Crash sau nhận trước khi lưu ACK | Đối chiếu messageId, không tạo lượt trùng |
| R33 | Wake all có child đang chờ question | Chuyển question sớm, gom kết quả đúng nhóm |
| R34 | Một child không trả lời nhưng có diff | Ghi thiếu reply, không tự giao lại |
| R35 | Child remote mất mạng rồi trở lại | Không đánh dấu hoàn thành khi offline |
| R36 | Dừng A1 khi A2 đã chạy | Không dừng nhầm A2 |
| R37 | Dừng parent giữa batch | Không hồi sinh việc thuộc turn đã dừng |
| R38 | Parent hết việc độc lập | Kết thúc lượt chờ wake, không poll |
| R39 | Đợi lệnh shell đang chạy | Dùng đúng command ID, không tạo child |
| R40 | Lịch sử đồng bộ chứa tool mới | Không để lọt prompt hoặc đối số riêng tư |

Ngoài 40 ca, chạy [thử nghiệm Task A/B](../task-workledger/acceptance.md) và ma trận tương thích. Mở rộng dần tới khoảng 100 ca chat bằng cách chọn từ các tình huống phù hợp trong bộ đo T3, thêm biến thể người dùng nói tiếng Việt, gián đoạn mạng, nhiều lượt và những lỗi thực sự gặp. Không nhân số ca chỉ bằng đổi tên project.
