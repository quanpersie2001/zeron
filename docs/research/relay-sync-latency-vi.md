# Zeron, T3 Code và Zoes — độ trễ từ lúc gửi đến lúc thấy chữ

Đọc working tree ngày 01/01/2027. HEAD tương ứng là Zeron `4d9625b04`, T3 Code `cd3b7437b0`, Zoes `9d3f7a01`. Zeron có thay đổi chưa commit. Các đường dẫn tính từ gốc từng repo. Chỉ Zeron có số liệu log cục bộ. Chưa có phép đo cùng thiết bị, mạng, provider và transcript cho cả ba.

## 1. Chẩn đoán theo triệu chứng

| Hiện tượng | Nơi kiểm tra đầu tiên | Cách phân biệt |
|---|---|---|
| Chat trên chính host vẫn nhảy chữ từng cụm | Nhịp commit 120 ms và chi phí dựng diff | So timestamp provider delta, segment commit, RPC frame và lần vẽ đầu tiên. Đường local cho phép hiển thị khi chưa bắt kịp cloud. |
| Chuyển chat dài, phải đợi mới thấy chữ cũ | Khóa mở doc dùng chung, đọc SQLite và import Loro | Đo riêng cache hit, cache miss, thời gian chờ khóa, import, preview và full mirror. |
| Gửi từ máy khác, hiện pending lâu | Slot sync, wake, hàng chờ, host nhận command | Ghép theo command ID từ lúc client ghi pending đến lúc host nhận và bắt đầu chạy. |
| Mất mạng rồi thấy chữ dồn lại | Reconnect, thiếu dependency, đọc checkpoint | Đếm số lần Parked, thời gian đến SYNC_DATA, queue depth và journal. |
| Máy chạy nhiều chat, quạt nóng hay reconnect dày | Vòng thu hồi và cấp lại slot | So số watcher, writer, chat có peer thật, wake job và số lần handoff theo phút. |

## 2. Bằng chứng trên máy

Đọc file đang hoạt động `~/.zeron/logs/zeron-engine.log` từ 27/12/2026 20h45 đến khoảng 01/01/2027 13h53 UTC. Không gộp file rotated. 14.428 dòng `chat2 client caught up` trên 477 chat, p50 404 ms, p95 817 ms, p99 1.437 ms, 58 mẫu trên 2 s. Mỗi lần hoàn thành được tính một mẫu nên các chat mở đi mở lại có trọng số lớn. Riêng phần ngày 01/01 UTC có 188 mẫu, p50 796 ms, p95 1.412 ms. File đang ghi nên số cuối có thể đổi.

`doc_host.rs:3356–3361` lấy thời gian từ sync_last_started tới lần scheduler quan sát caught_up. Không bao gồm toàn bộ thời gian chờ được cấp slot, không đo thời gian đến token đầu, không đảm bảo UI đã vẽ và bỏ sót lượt chưa hoàn thành.

**Đợt 12h–15h giờ Việt Nam ngày 30/12** có 10.027 lần caught up trên 80 chat. 56 chat hoàn thành 162–163 lượt mỗi chat. Trong 9.947 khoảng giữa hai lần liên tiếp của cùng chat, 7.667 nằm giữa 58 và 70 giây. Trung vị 56 lượt/phút. Ngoài khung giờ này, không nên lấy tốc độ đó làm mức nền.

Giả thuyết mạnh là scheduler luân phiên chat. 28 slot × 2 lượt/phút cho 56 lượt/phút khi bão hòa và mỗi lượt giữ 30 giây. Đây là đối chiếu với code hiện tại. Chưa xác minh binary ngày 30/12, lý do thu hồi slot và trạng thái focus. Cần log reason trước khi kết luận. Cũng có khả năng nhiều wake job hoặc batch chạy có chủ đích.

Toàn file có 6.405 dòng `a frame didn't reach the room` đều có lý do `the room has gone`. Theo `crates/sync/src/chat_frames.rs:15–21`, 4.974 là RELAY, 1.423 ANNOUNCE, 8 QUEUE_REQ. Nhánh `chat_relay.rs:706–725` ghi log khi room đóng hoặc channel đã đóng. Đây là các lần gửi frame không thành công, có thể xảy ra lúc dừng socket, kể cả khi không còn viewer. Không suy ra mất tin, tỷ lệ mất gói hay độ trễ từng chat. Trong ba giờ trên có 1.571 RELAY và 542 ANNOUNCE như vậy.

Toàn file còn có 1.360 lần chat2 dial failed, trong đó 465 lỗi lookup, 431 No route to host, 370 lỗi tới edge lúc refresh, 79 dial timeout. Một lần mất mạng có thể làm nhiều socket cùng báo lỗi. Cần nhóm theo đợt mạng trước khi quy cho edge hoặc app.

## 3. Zeron thực sự truyền gì

- Registry giữ danh mục workspace riêng với transcript. Xem `crates/client/src/live/mod.rs:17–35`, `crates/sync/src/registry.rs:116–129`. RPC điều khiển thiết bị, wake qua HTTP và room chat có vòng đời khác nhau. `docs/chat2-sync.md` mô tả kế hoạch cũ, không dùng các số đo wasm ở đó để kết luận về phiên bản này.
- Desktop ZGX gọi QueueCommand tại `apps/zgx/src/chat.rs:5121`. `crates/engine/src/rpc.rs:3571` chuyển sang `doc_host.rs:4890–4934`. Nếu không bị giữ để chờ điều kiện gửi, engine mở doc, lấy entry cuối làm based_on, ghi command Pending có ID và TTL, nudge host, chạy delivery. Client nhận commandId chưa có nghĩa provider đã chạy. Các mốc first_word có sẵn ở `doc_host.rs:4896,7115`, `sessions.rs:1638,7409,8064`.
- Với host khác, `doc_host_delivery.rs:98–169` gửi nudge. Sau bước attachment, đường dự phòng `doc_host.rs:5974–6005,6074–6079` cho đường sync thường 10 giây, kiểm tra mỗi giây rồi mới thử RELAY_COMMAND nếu còn cần. Điều kiện thoát là connected và pending_pushes bằng 0. Đây là tín hiệu transport. Cần đo riêng host ACK. Không cộng 10 giây vào mọi lần gửi. Viewer mobile có worker riêng ở `crates/client/src/live/delivery.rs:70`.
- Engine gom event, cập nhật SegmentWriter theo `crates/doc/src/constants.rs:5`, `crates/engine/src/sessions.rs:5646–5652,8021–8069,9793–9801`. Lần đầu hoặc sau khoảng yên có thể chạy ngay. Khi nguồn ra liên tục, timer thông thường cho khoảng 8,3 cập nhật/s. Các lần flush theo ranh giới sự kiện có thể khác. Đây là nhịp xuất dữ liệu, không phải FPS màn hình.
- Nhánh desktop local chạy WatchDocMessages với openingTail, partPatches và known nếu có, cộng WatchSendCommands ở `apps/zgx/src/chat.rs:3483–3535`. `rpc.rs:3751–3793` ưu tiên window, rồi known, rồi openingTail. `doc_host.rs:2614` mở bản local và kích hoạt sync, không đợi join thành công mới trả handle.
- Relay mặc định bật nếu không đặt biến môi trường, mode cụ thể còn tùy room và peer. `crates/engine/src/doc_host/relay.rs:26–33,189–199` chuyển local update sang `crates/sync/src/chat_relay.rs:420–459`. Khi to_room và vừa giới hạn kích thước, RELAY được chuyển ngay. Edge `edge/src/chat-room.ts:887–906` forward payload. Enqueue có lưu riêng ở `chat-room.ts:933–991` và `edge/src/chat-relay.ts:15–54`. Không có căn cứ nói mỗi token đều phải chờ checkpoint hoặc edge parse toàn bộ Loro.
- Khi thiếu dependency, Parked dẫn tới sửa gap với grace 750 ms. Hello có thể yêu cầu ngay. Đồng bộ bù chia fragment 64 KiB, cửa sổ 512 KiB ở `chat_relay.rs:13–28,446–478,517–619`. Viewer đã có doc có thể trì hoãn checkpoint nếu host online. Khi chat trên màn hình và checkpoint đang deferred, nhánh `crates/client/src/live/room.rs:1690–1695` cho đọc khi host offline hoặc đủ 8 giây. Doc rỗng không defer theo `room.rs:1162`.
- Viewer Rust import Loro, kiểm tra version vector, ghi inbox nếu có đổi rồi báo on_applied ở `room.rs:1123–1159`. `crates/sync/src/store.rs:931–942` thực hiện INSERT SQLite qua gate. Đo thời gian chờ và ghi ở đây trước khi tăng nhịp commit host. Bỏ journal có thể làm sai phục hồi sau crash.

## 4. Ba điểm nghẽn trong code

**Cấp slot.** `crates/engine/src/doc_host.rs:50–55,1665–1669,3356–3512` giới hạn 28 chat active, tối đa 4 lượt cấp mới mỗi pass cách nhau tối thiểu 100 ms. Budget chung `crates/sync/src/budget.rs:194–197` có 32 socket, 4 dial, 8 HTTP. Chat đã bắt kịp, không được bảo vệ, không pending và được relay cho phép đóng có thể nhả sau 10 giây idle hoặc ngay khi chạy nền. Có receiver messages, queue hoặc writer thì được bảo vệ. Khi tranh slot, chat được bảo vệ vẫn có thể bị thay sau quantum, trừ các điều kiện ưu tiên focus. Khi bị thay, protected tự nó đủ để đặt lại sync_requested. Đây là vòng lặp cần kiểm tra khi mở nhiều tab hoặc chạy nhiều subagent. Tăng cap có thể chỉ chuyển áp lực sang budget chung.

**Mở lạnh.** Cache hit trả handle sớm. Cache miss lấy mutex opening chung ở `doc_host.rs:2745`, đọc snapshot và import rồi mới nhả tại dòng 3038. Hai chat khác ID có thể chặn nhau khi mở lạnh. `rpc.rs:2789–2816` dùng spawn_blocking, nhưng chỉ sau host.open mới đọc tail 128 phần và gửi historyPending. Tail giảm công dựng preview, chưa giải quyết thời gian import trước đó. Thử khóa theo chat ID, giữ giới hạn tổng số import, kiểm tra race với retire, migration và duplicate open.

**Diff khi stream.** `doc_host.rs:2048–2074` lấy transcript_import, đọc entries dùng chung, chụp baseline và suy ra turn. Có cache Arc ở `crates/doc/src/schema.rs:833–845`. Tuy nhiên `crates/doc/src/transcript_delta.rs:302–361` vẫn tạo vector tham chiếu và bảng tra theo ID rồi duyệt danh sách. Wire có text append và part patch nhưng công diff vẫn tăng theo số entry đầu vào. ZGX còn kiểm order khi có orderSum tại `apps/zgx/src/chat.rs:3614–3630`. Đo CPU với 100, 1.000, 10.000 entry chỉ thay một phần cuối. Thử đường nhanh cho append khi thứ tự và revision nền còn khớp, fallback diff đầy đủ khi sửa cũ, reorder, continuation hay resync.

## 5. T3 Code và Zoes

**T3 Code.** Managed endpoint có provisioning tunnel ở `infra/relay/src/environments/ManagedEndpointProvider.ts:55–67`. Logic chat nằm trong server. `apps/server/src/ws.ts:3294–3317` đưa dispatchCommand qua `orchestration-v2/ThreadMessageIntake.ts:142`. Client có projection và sequence, resume qua afterSequence ở `packages/client-runtime/src/state/environmentThreads.ts:1823–1931`. Trong `apps/server/src/orchestration-v2/ThreadStream.ts:31–36,128–145`, cursor vượt high water hoặc replay quá 128 event hoặc quá 1 MiB encoded chuyển sang snapshot. Client có đường tải snapshot giới hạn và phân trang. Encoder theo subscriber ở dòng 662 thay phần text nối thêm bằng text-delta. Client gộp delta tương thích theo offset ở `environmentThreads.ts:877–941`.

Codex assistant và Claude dùng 50 ms ở `Adapters/CodexAdapter.ts:408,5299` và `Adapters/ClaudeAdapter.ts:12056,12150` dưới orchestration-v2. `Adapters/ProviderTextDeltaCoalescer.ts:109–145` đặt timer khi nhận delta, nên lần đầu có thể phải chờ. Plan Codex dùng 400 ms. `ProviderCommitBatch.ts:17–29` giới hạn 64 event, 1 MiB, có hàng đợi hữu hạn. Ngưỡng giữ transaction 100 ms khi có writer chờ không phải khoản chờ cố định cho mỗi token. Bài học là tách giao thức hiển thị khỏi biểu diễn lưu trữ, có cursor và giới hạn replay rõ ràng.

**Zoes.** Xét tuyến điện thoại nối pocketd qua WebSocket, hỗ trợ Tailscale theo README, không tính pushrelay là đường stream transcript. `packages/pocketd/internal/wsserver/wsserver.go:440–447` subscribe trước snapshot. `wsserver/orchestrator.go:174–178` với delivery.v1 có ACK sau commit, agent.delivery sau đó và dùng lại ID khi retry. `agent/agent.go:172,1024–1048,1084–1115` gom riêng *_draft mới nhất theo item ID với timer 33 ms, flush trước event thường. Draft phát qua Hub, event thường còn chuyển vào Sink. Đây là gửi item cập nhật, có thể lặp lại prefix dài hơn text-delta của T3.

`hub/hub.go:11–68` dùng buffer 1.024 thông điệp/subscriber. Publish không chờ subscriber chậm, có Drain cho burst, quá tải có thể bị ngắt và tải lại. `wsserver/wsserver.go:56,698–720` đọc mặc định 200 item, hỗ trợ sinceSeq, beforeSeq, epoch và maxSeq. Đơn giản cho viewer nhưng fan-out rộng có chi phí khi nhiều agent phát đồng thời. Việc truy cập được host là điều kiện quan trọng của tuyến này.

## 6. Thứ tự thử nghiệm

1. Instrument trước. Đo bằng đồng hồ monotonic trên từng máy, dùng command ID và revision nối trace. Tách queue → host nhận → provider delta đầu → commit → frame → paint. Không trừ trực tiếp timestamp giữa hai máy chưa đồng bộ. Bổ sung reason khi stop, tuổi slot, peer, focus, writer, pending và watcher. Lấy số liệu `sync_resources()` ở `doc_host.rs:4796–4841`. Không ghi nội dung chat.
2. Chạy 1, 28, 56 và 80 chat, tách tab nền chỉ xem khỏi writer thực và peer đang xem. Nếu lặp lại đợt trên, thử hạ ưu tiên watcher nền đã caught up, giữ wake/outbox và ưu tiên chat focus. Kiểm tra fairness và thời gian wake khi peer quay lại.
3. Với stream local, A/B 120 và 50 ms trên nguồn phát cố định. Theo dõi p95 khoảng giữa hai lần vẽ, CPU, byte/s, số lần journal và queue depth. Nếu chi phí tăng mạnh, thử draft tạm cho chat đang nhìn, gắn turn ID, offset và revision rồi thay bằng bản đã commit. Khi mất đoạn hoặc reconnect thì hủy draft và đọc bản chuẩn. Không chạy tool hoặc resolve command từ draft.
4. Với remote send, mô phỏng socket đứt nhưng RPC còn sống. Chỉ thử gửi dự phòng sớm khi host dedup bền vững theo command ID, kể cả khi cả hai đường đến cùng lúc hoặc host restart. Đảm bảo attachment đã sẵn sàng. Đo riêng ACK host và provider bắt đầu.
5. So cold open với 1 và 4 chat song song. Chỉ thêm cache tail có version nếu import chiếm phần lớn. Nếu thời gian nằm ở chờ mutex thì ưu tiên khóa theo chat. Giữ test mở trùng ID và khôi phục sau crash.

Chưa đủ dữ liệu để thay Loro hoặc viết lại relay. Nếu scheduler vẫn chiếm phần lớn chi phí sau khi sửa vòng đời watcher, có thể thử ghép nhiều subscription lên một kết nối thiết bị với quota từng chat và ưu tiên foreground. Đây là thay đổi giao thức lớn hơn, cần kiểm tra hiện tượng backlog một chat chặn các chat khác.

## Phụ lục — kiểm tra lại log

Chạy bằng Python 3. Chỉ in số tổng hợp. File có thể đã rotate hoặc có thêm dòng sau thời điểm khảo sát.

```python
from collections import Counter
from datetime import datetime
from pathlib import Path
import re

path = Path.home() / ".zeron/logs/zeron-engine.log"
samples, today, gaps = [], [], []
last, counts, frames = {}, Counter(), Counter()
with path.open(errors="replace") as log:
    for line in log:
        if "a frame didn't reach the room" in line:
            frames[line.split("kind=")[-1].strip()] += 1
        if "chat2 client caught up" not in line:
            continue
        match = re.search(r"chat=(\S+) elapsed_ms=(\d+)", line)
        if not match:
            continue
        chat, ms = match.groups()
        samples.append(int(ms))
        if line.startswith("2027-01-01"):
            today.append(int(ms))
        if "2026-12-30T05" <= line[:13] < "2026-12-30T08":
            t = datetime.fromisoformat(line[:26])
            if chat in last:
                gaps.append((t - last[chat]).total_seconds())
            last[chat] = t
            counts[chat] += 1
for series in (samples, today):
    series.sort()
    if series:
        print(len(series), [series[round((len(series)-1)*p)] for p in (.5,.95,.99)])
print(sum(counts.values()), len(counts), len(gaps), sum(58 < g < 70 for g in gaps))
print(Counter(counts.values()), frames)
```
