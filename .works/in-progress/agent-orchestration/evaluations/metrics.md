# Cách chấm và so sánh

| Chỉ số | Đơn vị và cách đọc |
|---|---|
| Hoàn thành đúng | Số lượt đạt mọi điều kiện bắt buộc trên số lượt hợp lệ. Báo riêng ca không hỗ trợ và lỗi hạ tầng |
| Hành động sai | Số đích sai, ghi thừa, approval trái quyền, prompt bị lộ hoặc kết quả bị mất |
| Hiệu quả | Số tool calls, số thao tác RPC thật, retry, poll, thời gian và token mỗi ca |
| Phối hợp | Số lần người dùng phải nhắc, số transcript phải đọc lại, xác định đúng việc cần kiểm tra tiếp |
| Compact | Mục bị sót, lời dặn bị vi phạm, cách hỏng bị lặp và độ trễ tới lần nhận Task tiếp theo |

So sánh trên cùng fixture, model, giới hạn lượt, tình trạng mạng giả và quyền. Thay từng yếu tố một. Chạy lại nhiều lần nếu model không xác định. Báo mẫu số theo provider, đường gọi và nhóm ca. Không lấy điểm trung bình tốt để bỏ qua lỗi quyền hoặc mất dữ liệu.

**Ngưỡng đề xuất.** Mọi regression test xác định liên quan phải đạt. Một trace vượt quyền hoặc mất kết quả chặn phát hành phần bị ảnh hưởng. Sửa wording cần có ca thể hiện lỗi cũ, xác nhận cải thiện và rà trường hợp từng đạt nay trượt. Với thử nghiệm model ít mẫu, báo từng lần và giữ kết luận ở mức thăm dò.

**Chi phí.** Chạy 8 ca nhanh, rồi 40, sau đó mở rộng khi có căn cứ. Chốt ngân sách, cách cấp quota và nguồn tính phí trước khi chạy thật. Không coi ước tính giá trong khảo sát cũ là giá hiện hành. Dữ liệu ghi lại chỉ gồm hành động, phản hồi đã lọc và kết quả. Không lưu reasoning riêng tư hoặc khóa API.
