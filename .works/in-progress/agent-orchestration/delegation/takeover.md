# Take over · chuyển child chat sang parent khác

[Trang chính](../README.md) · [Assignment](assignment.md) · [Delivery](delivery.md) · [Teleport](../teleport.md)

Parent A hết quota. Người dùng mở chat B và nhắn “takeover chat A và child của nó”. Agent B gọi `take_over_children {"from": "<chat A>"}` và làm luôn, không có nút hay bước xác nhận. Take over đổi **parent**, Teleport đổi **máy chạy**.

## Hành vi

- Chuyển mọi child chat trực tiếp, chưa archive của A. Side chat và Branched chat ở lại.
- Child đang chạy vẫn chạy, xong thì báo về B như bình thường.
- Tool trả về từng child: trạng thái, kết quả gần nhất, câu hỏi đang mở. B trả lời câu hỏi, approval vẫn do người dùng.
- A không còn điều khiển các child đó. Stop, Archive hay Delete A không ảnh hưởng đến chúng.
- Child có quyền rộng hơn B thì từ chối và không chuyển gì.
- Gọi lại trả về danh sách rỗng, trừ khi A có child mới.

## Giới hạn

- A và B cùng một máy. Chưa hỗ trợ Cloud và voice. Child có thể ở máy khác.
- Tin đang gửi dở có thể vẫn tới A.
- App crash đúng lúc chuyển thì yêu cầu takeover lại.

## Không làm

Sổ lịch sử chuyển, sửa bù sau restart, dò A đã xem kết quả nào, gửi lại kết quả. Bản đầu có những phần này, phình lên hơn 2.200 dòng và đã viết lại còn khoảng 350.
