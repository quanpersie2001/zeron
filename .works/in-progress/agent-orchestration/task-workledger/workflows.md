# Workflow Task

[Chuẩn nội dung Task](README.md) · [Cách đo](acceptance.md)

## W1 · Một chat dài qua nhiều lần compact

1. Người dùng muốn sửa lỗi mất kết quả child. Agent ghi mục tiêu, điều kiện kiểm tra, việc còn mở và lời dặn “Mỗi lúc chỉ chạy một bản build” kèm nguồn.
2. Tăng giới hạn retry chỉ khiến lỗi xuất hiện muộn hơn. Ghi `failed` và lý do ngay khi biết kết quả. Không chờ đến cuối phiên vì compact có thể xảy ra giữa lượt.
3. Người dùng thay đổi một yêu cầu. Giữ cả hai lời gốc, ghi rõ yêu cầu nào thay thế yêu cầu nào. Nếu chưa rõ, hỏi lại trước khi tự bỏ điều kiện cũ.
4. Khi tiếp tục sau compact, đọc mục tiêu, lời dặn còn hiệu lực, quyết định, cách đã thử, `now` và các item liên quan. Nếu đang có build, xem kết quả trước khi chạy thêm.
5. Cập nhật `outcome` của mục đang làm và ghi bước tiếp theo vào `now`. Nếu còn thiếu kiểm tra restart, ghi rõ phần thiếu để chat sau tiếp tục.

Nếu chưa ghi một thông tin trước compact, Task không thể tự khôi phục thông tin đó. Khi cần, tra lại tin nhắn gốc bằng `read_chat`. Nếu chưa truy cập được nguồn, nói rõ điều chưa biết.

## W2 · Hai chat sửa, một chat kiểm tra

Dùng [ví dụ W7](README.md). A, B và R là tên chat minh họa. Quyền đến từ phạm vi được cấp cho chat. Cùng một chat có thể sửa mục này và kiểm tra mục khác.

| Mốc | Cập nhật | Chat tiếp theo đọc được gì? |
|---|---|---|
| 1 | A bắt đầu F-01, B bắt đầu F-02. Cả hai ghi `doing` cho mục của mình. | Ai đang xử lý từng mục và cách kiểm tra |
| 2 | B sửa F-02, ghi `done` và nêu mới thử trong cùng tiến trình. | R có thể kiểm tra restart ngay, chưa cần chờ A |
| 3 | A sửa F-01, ghi `done` và kết quả test. | Đây là thời điểm của ví dụ W7. Cả hai mục đã sửa, Task vẫn mở |
| 4 | R kiểm tra F-01 đạt nhưng vẫn tái hiện F-02 khi restart. R ghi nhận xét, mở lại F-02 bằng cùng ID và cập nhật `now`. | B thấy cách tái hiện và biết lần sửa trước thiếu gì |
| 5 | B sửa tiếp F-02, cập nhật kết quả mới. | R thấy lần sửa sau chưa được kiểm tra lại |
| 6 | R thử lại hai điều kiện trên cùng môi trường và ghi kết quả. | Chat tổng hợp có thể đối chiếu với `doneWhen` và cập nhật Task |

Nếu R bị compact ở mốc 5, bản tiếp tục có thể ngắn như sau.

```text
W7 đang mở. Chỉ chạy một build mỗi lúc.
F-01 đã kiểm tra đạt khi parent bận.
F-02 từng lỗi sau tám lần gửi và restart. B vừa sửa tiếp.
Tiếp theo thử lại F-02 sau restart, rồi kiểm tra cả hai điều kiện.
```

Nếu R gửi nhận xét muộn về lần sửa trước, ghi rõ điều đó trong Note. Khi không biết nhận xét ứng với lần sửa nào, để ngỏ kết luận và kiểm tra lại. Không yêu cầu commit hoặc mẫu báo cáo riêng.

## W3 · Đổi chat hoặc provider

Chat mới có quyền đọc cùng Task. Lấy `now`, các item và ghi chú liên quan. Không cần sao chép toàn bộ transcript. Nếu máy nguồn mất kết nối, phân biệt phần đã lưu với phần chưa xác nhận. Khi một assignment bị dừng, giữ nguyên kết quả đã ghi và cho biết việc nào còn dở. Nếu đổi Task trong cùng một chat, hiển thị mục tiêu đang hoạt động trước khi ghi.

## Ví dụ ngoài lập trình

A tổng hợp yêu cầu từ ba buổi họp, B rà các câu hỏi chưa có người trả lời. A ghi “Đã đọc hai buổi, còn thiếu biên bản hôm thứ Sáu”. B ghi “Cần xác nhận ngày phát hành”. Chat mới có thể làm tiếp chỉ từ hai outcome và lời dặn về phạm vi. Không cần Git, reviewer hay một quy trình riêng.
