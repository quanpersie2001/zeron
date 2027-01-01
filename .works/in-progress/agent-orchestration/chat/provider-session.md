# Phiên provider và ngữ cảnh

[Glossary](../glossary.md) · [Quan hệ chat](hierarchy.md) · Dùng bởi: [Side chat, Branch](../../../done/side-chat-branch.md) · [Sửa tin nhắn](../../message-edit/README.md) · [Teleport](../teleport.md)

File này trả lời: một lượt chạy nối vào phiên nào của provider, và khi không nối được thì agent nhận lịch sử bằng cách nào. Đối chiếu code ở `master` @ `c9a5e5b33`.

## Hiện trạng

| Phần | Trạng thái |
|---|---|
| Transcript khi không có phiên | Đã có, một bộ dựng dùng chung |
| Nối phiên thất bại thì phiên mới vẫn nhận lịch sử | Đã có cho Claude, Codex, Pi, OpenCode và ACP (`take_recovery_prompt_for`) |
| Dấu lượt | Đã có (`TurnMark`) |
| Ghi checkpoint sau mỗi lượt | **Đang tắt** từ #23. Hàm lưu và đọc trong `run_journal.rs` vẫn còn |
| Một hàm tìm phiên | Chưa có |
| `fork_session` | Chưa có. Cách tách đã thử với bốn provider |
| Biên nhận gửi | Chưa có |

Thứ tự làm nằm ở [kế hoạch sửa tin nhắn](../../message-edit/plan.md).

## Mỗi lượt quyết định thế nào

1. Có phiên hợp lệ: nối tiếp phiên đó.
2. Không có phiên, không có lịch sử cần mang theo: mở phiên mới.
3. Có lịch sử, có checkpoint, cùng provider, cùng thư mục và provider hỗ trợ: gọi `fork_session`, rồi nối vào phiên vừa tạo.
4. Còn lại, kể cả khi bước 3 lỗi: mở phiên mới và gửi kèm transcript.

## Tìm phiên

Hiện phiên được tìm ở bốn nơi: bộ nhớ, dòng chat, journal, dấu trong doc. Client còn gửi lên `resume`. Logic nằm rải ở `resume_for`, `owned_session`, `own_provider_session` và `journal_harness_session`. Gom về **một hàm**:

1. Doc có phiên gắn đúng thế hệ lịch sử hiện tại, đúng provider và thư mục: dùng nó.
2. Không có, và chat chưa từng bị sửa (thế hệ 0): theo thứ tự cũ.
3. Không có, và chat đã bị sửa: coi như không có phiên. Mọi nguồn khác bị bỏ qua.

- **Thế hệ lịch sử** là `history.generation` trong doc, tăng mỗi lần [sửa tin nhắn](../../message-edit/design.md). Nó khác với **thế hệ quyền chạy** của [Teleport](../teleport.md). Không dùng chung trường.
- `ProviderSessionMark` thêm trường tùy chọn `generation`. Dấu có trường này là một ràng buộc: phiên thuộc về chat ở đúng thế hệ đó. Dấu không có trường này giữ nghĩa cũ.
- Ghi ràng buộc khi `fork_session` vừa tạo phiên, hoặc khi một lượt ở thế hệ lớn hơn 0 bắt đầu phiên. Dùng thế hệ mà lượt đọc được lúc bắt đầu, để lượt cũ ghi muộn không tự nhận là hợp lệ.
- Ràng buộc phải nằm trên đĩa trước khi lượt được coi là đã có phiên. Ghi lỗi thì lượt sau mở phiên mới kèm lịch sử. Provider từ chối phiên thì xóa ràng buộc.
- Chạy thường, phục hồi và hâm nóng đều đi qua hàm này. Đường gửi vào tiến trình đang ấm chạy trước bước tìm phiên, nên tiến trình phải nhớ thế hệ lúc khởi chạy và không được dùng khi đã lệch.

## Khi nào gửi kèm lịch sử

"Có phiên" và "phiên đã nhận lịch sử" là hai chuyện. Nếu tin đầu là lệnh gạch chéo, phiên đã có nhưng lịch sử chưa gửi.

| Tình trạng | Gửi gì |
|---|---|
| Phiên mới hoàn toàn | Mọi tin trước tin hiện tại |
| Nối phiên, `forkHistorySession` trùng phiên này | Không gửi lại. Phiên từng vắng mặt do đổi provider thì gửi phần sau mốc `seen` |
| Nối phiên, chưa nhận lịch sử | Đến điểm xa nhất trong ba: phần `Fork` cuối, lần đổi provider cuối, `history.throughEntryId` |

- `forkHistorySession` là bằng chứng duy nhất rằng lịch sử đã tới nơi. `fork_session` thành công thì ghi luôn.
- Không tăng `seen` khi phiên còn nợ lịch sử.

## Transcript

Giới hạn hiện có: tổng 80.000 byte, mỗi tin 8.000 ký tự, output mỗi tool 600 ký tự. Khi vượt tổng:

1. Giữ yêu cầu đầu tiên của người dùng.
2. Lấp phần còn lại từ mới nhất trở về trước.
3. Ghi số tin bị lược và chỉ agent đọc lại bằng `read_chat`. Giao diện báo cho người dùng bằng một dòng nhỏ.

Chỉ câu mở đầu khác nhau theo tình huống. Side chat luôn nhận lời dẫn "chỉ trả lời câu hỏi, không làm tiếp việc của chat chính", kể cả khi dùng `fork_session`.

## `fork_session`

```rust
enum ForkSupport { None, Tip, Checkpoint }

fn fork_support(&self) -> ForkSupport { ForkSupport::None }

/// Creates a new provider session holding `from`'s history through `checkpoint`.
/// Sends no prompt and leaves `from` unchanged.
async fn fork_session(&self, from: &SessionRef, checkpoint: Option<&str>) -> Result<String, HarnessError>;
```

- **Không gửi tin nào.** Nhờ vậy lỗi luôn xảy ra trước khi gửi, và chuyển sang transcript không thể gửi hai lần.
- ID trả về phải khác ID nguồn, trùng thì coi là lỗi.
- `Tip` chỉ dùng được khi checkpoint là lượt cuối của phiên nguồn.
- Provider không tách được mà không gửi tin thì báo `None` và dùng transcript.

## Checkpoint

Ghi khi lượt kết thúc với `outcome: completed`: `entryId` cuối lượt → provider, `sessionId`, `cwd`, mã checkpoint. Không ghi cho lượt lỗi, bị dừng hay của subagent. Nằm cạnh run journal, chỉ ở máy chạy chat, không đồng bộ, và bị xóa cùng chat. Thiếu checkpoint thì dùng transcript.

Đã thử ngày 30/12/2026. Cả bốn provider tách được ở giữa phiên, phiên gốc không đổi, checkpoint sai thì báo lỗi:

| Provider | Mã checkpoint | Cách tách |
|---|---|---|
| Claude 2.1.358 | `uuid` của tin assistant cuối lượt | `--resume <id> --fork-session --resume-session-at <uuid>` |
| Codex 0.180.0 | `turn.id` trong `turn/completed` | `thread/fork` với `lastTurnId`, tính cả lượt đó |
| Pi 1.12.0 | `leafId` từ `get_entries` | RPC `fork` với `entryId` là tin người dùng ngay sau checkpoint; không có tin đó thì `clone` |
| OpenCode 2.5.1 | ID tin assistant cuối lượt | `POST /api/session/{id}/fork`, `before` là tin người dùng ngay sau |

**Bật lại việc ghi:** lấy phần đã gỡ bằng lệnh dưới. Lượt chạy trong lúc tắt sẽ không có checkpoint, nên cần bật trước bản phát hành đầu tiên của fork.

```sh
git diff c9a5e5b33 a26ef0fce -- crates/engine/src/sessions.rs crates/harness/src/pi/mod.rs \
  crates/engine/tests/turn_checkpoints.rs crates/harness/tests/pi_rpc.rs
```

Diff này chỉ chứa phần ghi checkpoint và test của nó, áp thẳng được lên `c9a5e5b33`. Áp lên bản mới hơn thì xem lại xung đột.

## Biên nhận gửi

**Lỗ hổng hiện có:** engine đánh dấu lệnh đã xử lý trước khi chạy. Máy tắt ở khoảng giữa thì lệnh bị từ chối với lời nhắn "retry to send again". Journal không phân biệt được "chưa gửi" với "đã gửi", vì nó chỉ ghi sự kiện từ provider và ghi trễ.

**Cách bù:** ghi ID tin xuống đĩa ngay trước khi giao prompt cho agent, ở cả đường khởi chạy lẫn đường gửi vào tiến trình ấm. Xóa khi lượt kết thúc. Không có biên nhận nghĩa là chắc chắn chưa gửi.

| Khi mở lại, lệnh `Run` đã đánh dấu mà chưa có kết quả | Ai xử lý | Làm gì |
|---|---|---|
| Không có biên nhận | Bộ chạy lệnh (`drain_commands`) | Chạy lại từ đầu |
| Có biên nhận | `recover_stale` | Đóng lệnh, rồi phục hồi lượt như hiện nay |

- `recover_stale` phải tìm thêm các chat còn biên nhận mở, vì máy có thể tắt trước sự kiện đầu tiên.
- Áp dụng cho mọi lệnh `Run`. Lệnh tạo trước khi có tính năng này giữ cách cũ, để lần nâng cấp đầu tiên không gửi lặp.
- Có biên nhận mà chưa rõ provider đã nhận hay chưa thì không hứa "đúng một lần".
- Đây là một mốc trên một máy. Nếu [thực thi bền vững](../execution.md) chọn kho lệnh chung, đưa mốc này vào kho đó thay vì giữ hai bản ghi.

## Câu hỏi mở

- Claude có lưu phiên vừa tách khi chưa gửi tin nào không?
- OpenCode 1.x có tách được không?
- Phiên Codex dùng định dạng lịch sử cũ báo lỗi gì khi tách? Theo code tham khảo thì không tua theo lượt được.
