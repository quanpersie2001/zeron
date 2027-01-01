# Delegating in the background

A chat hands work to child chats, on any provider and any of the person's devices, and ends its turn. Zeron's engine on
the parent's device watches the children, the parent reads **Waiting**, and it is woken once with what settled. Nothing
in it needs a live runtime or a blocking tool call, so it works the same for every harness.

The UI calls a delegated chat a **Child chat**. **Subagent** means a provider's
own child agent (Claude, Codex, and so on). The wire value stays `kind: "subagent"`.
Only the person opens side chats. Agents cannot create them, and sending to a
side chat does not register delegated work.

Code: `crates/proto/src/delegation.rs` (types, the wake message), `crates/engine/src/delegation.rs` (store and
supervisor), `crates/engine/src/sessions.rs` (the holdback), `crates/mcp/src/tools/delegation.rs` (tools).

## Who has it

Background delegation is always enabled for Zeron child chats (devices advertise `async-delegation-v1`).
A run is told at launch (`ZERON_ASYNC_DELEGATION`: `parent`, or `child` for a delegated chat).

## Tasks

`create_chat` with a prompt (kind subagent), or `send_message` to a subagent child, registers a `DelegatedTask` on the
parent's engine **before** the message goes out, with the child's row as it stands then as the baseline. Tasks live in
`delegated-tasks.json` in the profile's store and survive restarts. A cohort is what one parent turn started
(`parentTurnId`, that turn's opening message).

A task settles on the first end of the child that moves past its baseline: completed, failed or stopped, or the child
archived or deleted. The child is watched by its synced session row, local or remote alike. A row nobody refreshes says
nothing: a child whose device sleeps is still running (`unreachable` in `task_status`), never failed. A child whose own
turn ended into a wait isn't done. The reply is read from the child's transcript, which may sync after its row (retried
with backoff, two minutes for another device); unread in time, the wake says so and points at `read_chat`.

A later message to the same child supersedes its open task.

A turn cut off by its own engine stopping isn't over: its row's outcome says `resumes`, and the next start picks it up.

With no project, device or folder named, a child works in its parent's folder (or a new scratch folder when the parent uses home). The message a parent sends a child tells
it that its final reply goes back by itself; messaging the parent to report is refused unless the child says it must
(`peer: true`).

## Waiting, and the end held back

`Inner::set_status_with_completion` is where every turn's end is published. While the chat has a task whose result it
hasn't been told, an end there keeps its `last_completed_turn` and outcome back, and the row reads `waiting` with the
runtime's own waits and the open tasks together (`WaitingKind::SubagentChat`, with the child, device and harness). A
turn starting drops the held end (it marks its own); nothing left to wait for releases it. So "finished" (the banner,
the chime, a push, `wait_for_turn`) is said once.

A turn whose only open tool calls block on another chat (`wait_for_turn`, or `mode: "wait"`) sets
`Session::blocked_on_wait`: it reads Waiting too, with `status` still `Working`.

## The wake

When the parent has no turn in flight, everything settled within 800 ms of the last goes in one message
(`wake: "all"`: once the whole cohort has). It is marked `Delivered` before it's sent and `Acknowledged` once its turn
starts; a stop between the two finds it missing from the transcript on boot and sends it again. It isn't a queue row, so
a paused queue never holds it. Transcripts show nothing of it: the agent goes on with what came back, as after a native subagent's return
(the working line shows while its turn starts). The children's replies in it are quoted so nothing in them can end
their block or pass for another chat's message.

A result a tool call already returned (`mode: "wait"`, `wait_for_turn`) is acknowledged and not sent again. A blocking
call that times out goes on in the background.

## In the transcript

The call that hands work over is a line on the transcript's activity tree and a row a chat (`ds/delegation`): how each
stands now (it follows the chat), its title, agent and device; a click opens it. Which chat each request became is said by Zeron's MCP server as the call goes
(`NoteHanded` → `AgentEvent::Handed`), since harnesses drop MCP results before the engine sees them. The transcript keeps
titles, agents, recipients and chat ids of these calls, never the prompt or message (`delegation::badge`).

A parent waiting is under way: it stays on the sidebar's Working shelf, its row as it was, with Waiting's glyph. What it
waits on, and for how long, is on its hover card.

## Questions and approvals

A child's question wakes a waiting parent after 5 s, with its request id for `respond_to_input`; answered or dismissed
first, the wake is dropped. An approval is never an agent's to give here. Both show on the child's row in the
parent's Child chats tray (an approval with Allow once and Deny, a short question with its options to press), whose rows come first and whose tab and pill wear the ask, and on the parent's own
row in the sidebar. Nothing opens itself.

## Stop

Stop on a parent (working or waiting), or archiving it, interrupts its open children wherever they run, disposes their
results, and closes the cohort: anything that turn still tries to start is refused. A waiting parent stopped this way
reads stopped, not finished. Each child also has its own Stop in the Child chats tray.

## Reaching other chats

With it on, an agent acts on its own children. `send_message`, `interrupt_chat`,
`respond_to_input` and `archive_chat` on any other chat need `peer: true`, for when the person asked, it's answering a
message that chat sent, or there is no other way. Standalone chats (`kind: "chat"`, on any device) are still there for
the same cases. Reading chats is open.

## Access

A child asked for no access mode gets the broadest of its harness's modes no wider than its parent's. A mode asked for
and not supported is refused.

## Taking over Child chats

When a Parent chat can't go on (its Provider is out of quota, say), the person opens another top-level chat on the
same engine and asks it to take over the first one. Its agent calls `take_over_children` (see
[mcp.md](mcp.md#taking-over-child-chats)), which moves the Child chats at once and reports what came with them. They
keep running where they are: same device, folder, worktree, Provider and provider session. Nothing runs again. Code:
`crates/engine/src/takeover.rs` and the ledger in `crates/engine/src/delegation.rs`.

**Refused**, and nothing moves, when either chat is a voice chat, a Child chat, not yet known to be top-level, on
another engine or on Cloud, when the calling chat is archived, when the other chat is missing or the same chat, and
when a chosen chat isn't a Child chat of it (a side chat or branch stays), is archived with no result due, is on
Cloud, or may do more than the calling chat (sandbox or access; a Child chat's missing config or unrecognised sandbox
counts as more, and a calling chat without config has no cap). Archived Child chats with a result due come by
default. One take-over is weighed at a time: of two that take one Child chat, one wins and the
other moves none of its list.

**The ledger decides.** One locked change re-points every task of the chosen Child chats and stores a move record
(its tasks, which results the old Parent chat may have seen, whether the rows are done). It is synced to disk before
it counts; if it can't be saved, nothing changed. Then the Child chats' rows get the new `parentChatId` (that field
only, never on a deleted chat). Until they do, the ledger wins: a Child chat's Parent chat is its latest move's for
another take-over and for deleting a chat with its children. The supervisor retries unfinished rows as it goes, and
on every start checks the rows of every recorded move, since a row marked done may not have reached the disk.
The last fifty finished records are kept. An old ledger loads as before, and an engine without this feature still
reads the new one (it ignores `moves`, `folders`, `turnChatId` and `mayHaveSeen`).

**Results.** Pending ones stay pending. One on its way to the old Parent chat goes back to pending. One it acknowledged
goes back to pending unless the turn that wake opened completed normally (its `TurnMark`); if it did, it isn't sent
again, and its wake's message id is dropped so a later move keeps it consumed. One read through a wait tool is
consumed. Disposed and cancelled work is never revived. Due results reach the
new Parent chat by the ordinary wake once its turn is over, marked when the old one may already have seen them. A wake
is checked right before it is sent: if any of its tasks moved, none of it is sent and what is still the chat's goes back
to be woken again. A late callback changes a task only if it is still that chat's and still carries that wake's
message id; so do the old Parent chat's cancel, acknowledge and discard, and the restart recheck. A follow-up the new
Parent chat sends keeps a result that came with the take-over.

**Questions** the Child chats have open are in the tool's reply, with the request id and each question's id, text and
options, and count as told there. Approvals stay with the person.

**Groups.** A task keeps its turn and `wake` policy; `turnChatId` names the chat that turn belongs to, so each Parent
chat waits only on its own part of a `wake: "all"` group, and two chats' `start` turns stay apart, in waits and in
what a Stop closes.

**The old Parent chat** loses them at once: its Stop, archive and delete no longer reach them, it can't send them work,
cancel or acknowledge their tasks; a send to one is refused with the chat that has it now. A Child chat whose folder
came from the old Parent chat keeps working in that folder, which the ledger keeps, even once the old chat is gone. Taking them on again, or back, is another take-over.
