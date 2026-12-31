local opened_at = 0
local Icon = require("@self/icon")
local Menu = require("@self/menu")
local Button = require("@self/button")
local Markdown = require("@self/markdown")
local UserMessage = require("@self/user_message")
local Lightbox = require("@self/lightbox")
local ReplyPicture = require("@self/reply_picture")
local Visual = require("@self/visual")
local Activity = require("@self/activity")
local Delegation = require("@self/delegation")
local tree_line = require("@self/tree_line")
local status = require("@self/status")
local Working = require("@self/working")
local Mark = require("@self/mark")
local glass = require("@self/glass")
local control = require("@self/control")
local Quote = require("@self/quote")
local InlineQuotes = require("@self/inline_quotes")
local MessageRail = require("@self/message_rail")
local ComposerCargo = require("@self/composer_cargo")
local Shared = require("@app/screens/chat/shared")
local SelectionMenu = require("@self/selection_menu")
local Rail = require("@self/rail")
local motion = require("@self/motion")
local locale = require("@self/locale")
local FileCards = require("@app/screens/chat/file_cards")
local FileLinks = require("@app/screens/chat/file_links")
local sessions = require("@account/sessions")

export type Tool = Activity.Tool
export type Message = {
	id: string,
	role: "user" | "assistant" | "switch" | "origin" | "wake",
	text: string,
	attachments: { UserMessage.Attachment }?,
	at: string?,
	copy: string?,
	model: string?,
	tools: { Tool }?,
	blocks: { Block }?,
	runs: { { key: string, n: number, guess: number, sum: string } }?,
	branches: boolean?,
	omitted: number?,
	streaming: boolean?,
	started: number?,
	worked: number?,
	turn_from: number?,
	waiting: ("sending" | "working" | "failed")?,
	send_error: string?,
	since: number?,
	compact: { Block }?,
	from: string?,
	to: string?,
	from_mark: Mark.Name?,
	to_mark: Mark.Name?,
	sender: { chat: string, title: string }?,
}

export type Props = {
	messages: State<{ Message }>,
	offset: State<number>?,
	name: string?,
	ref: Ref?,
	draft: State<Draft>?,
	on_mention: ((q: Quote.Quote) -> ())?,
	on_attach: ((q: Quote.Quote) -> ())?,
	on_branch: ((m: Message) -> ())?,
	branch_locked: (() -> string?)?,
	branch_offered: (() -> boolean)?,
	on_add_to_chat: ((m: Message) -> ())?,
	can_add_to_chat: (() -> boolean)?,
	on_side_chat: ((q: Quote.Quote) -> ())?,
	can_ask_side: (() -> boolean)?,
	quote_key: string?,
	on_retry: ((id: string) -> ())?,
	turn_state: ((m: Message, sending: boolean) -> TurnLine?)?,
	on_jump: (() -> ())?,
	on_jump_width: ((w: number?) -> ())?,
	beside: (() -> number?)?,
	keep: State<Anchor?>?,
	compact: (() -> boolean)?,
	measure: (number | () -> number)?,
	side: number?,
	fade_lead: number?,
	foot: (() -> number)?,
	foot_target: (() -> number)?,
	was_at_end: (boolean | (id: string) -> boolean?)?,
	session: State<string?>?,
	pictures: ReplyPicture.Pictures?,
	sent_pictures: ReplyPicture.Pictures?,
	open_link: ((target: string) -> ())?,
	open_path: ((target: string) -> ())?,
	path_menu: ((target: string) -> Markdown.LinkMenu?)?,
	path_tip: ((target: string) -> any?)?,
	file_link: ((target: string) -> boolean)?,
	file_cards: Markdown.FileCards?,
	link_owner: (string | () -> string?)?,
	link_panel: (string | () -> string?)?,
	chat_of: ((id: string) -> { title: string, mark: Mark.Name?, status: string?, detail: string? }?)?,
	open_sender: ((chat: string, title: string) -> ())?,
	link_menu: ((target: string) -> Markdown.LinkMenu?)?,
	link_chip: ((target: string, label: string?) -> Markdown.LinkChip?)?,
	link_code: Markdown.Code?,
	link_busy: (() -> string)?,
	link_reply: ((reply: string) -> any?)?,
	find: TranscriptFind?,
	on_open_subagent: ((sub: { ref: string, title: string?, status: string? }) -> ())?,
}
export type Anchor = { id: string, dy: number }
export type TranscriptFind = {
	query: () -> string,
	current: () -> { key: string, block: number, k: number, row: number }?,
}
export type Draft = { id: string, text: string, part: string?, part_text: string?, thought: string?, thought_text: string? }
export type Block = {
	id: string,
	kind: "text" | "tools" | "work" | "visual" | "display_failed" | "images" | "delegated",
	text: string?,
	images: { { id: string, path: string, name: string? } }?,
	path: string?,
	source: string?,
	title: string?,
	device: string?,
	tools: { Tool }?,
	summary: string?,
	live: boolean?,
	blocks: { Block }?,
	what: ("subagents" | "chats" | "message")?,
	tasks: { Handed }?,
}
export type Handed = { title: string?, chat: string?, agent: Mark.Name?, pending: boolean?, failed: boolean? }

local ESTIMATE = 96
local PROSE: any = {
	field = "text",
	size = 15,
	line = 24,
	most = 684,
	markdown = { paragraph = 16, heading = 12, item = 4, code = 20, table = 37 },
}
local ROW_ESTIMATE: any = {
	by = "role",
	cases = {
		user = { height = 64, text = { field = "text", size = 15, line = 24, most = 520 }, has = { omitted = { height = 48 } } },
		origin = { height = 36 },
		wake = { height = 0 },
		assistant = {
			height = 40,
			has = {
				blocks = {
					each = "blocks",
					item = {
						by = "kind",
						cases = {
							text = { height = 12, text = PROSE },
							tools = { height = 38 },
							work = { height = 38 },
							display_failed = { height = 36 },
							delegated = { height = 82 },
						},
						default = { height = 320 },
					},
				},
				runs = { each = "runs", item = { height = 3600 } },
			},
		},
	},
	default = { height = ESTIMATE },
}
local ACTION, CLEAR, MARGIN, FOOT = 32, 6, 8, 46
local WATCH = 200

local TAIL = 32
local TURN_GAP = 16
local SEAM_GAP = 6

local TRACING = ui.shared("trace.transcript", false):peek() == true
local function trace(what: string, ...: any)
	if TRACING then
		print(`zeron-zgx: transcript {math.floor(ui.now())} {what}`, ...)
	end
end

local LANE = 32
local LANE_TOP = 8

local COPIED = ui.state("transcript_copied", {} :: { [string]: boolean })

local function is_seam(m: Message): boolean
	return m.role == "switch" or m.role == "origin"
end

local function strip(m: Message, row: State<Message>, hovered: () -> boolean, add: ((m: Message) -> ())?, can_add: (() -> boolean)?, branch: ((m: Message) -> ())?, locked: (() -> string?)?, offered: (() -> boolean)?): Node
	local mine = m.role == "user"
	local open = ui.use_state(false)
	ui.effect(function()
		local now = row:get()
		if now.id ~= m.id or not now.branches or now.streaming or (offered and not offered()) then open:set(false) end
	end)
	local function set_copied(on: boolean)
		local all = table.clone(COPIED:peek())
		all[m.id] = if on then true else nil
		COPIED:set(all)
	end
	local function is_copied(): boolean
		return COPIED:get()[m.id] == true
	end
	local stop: (() -> ())? = nil
	local function copy()
		local words = row:peek().copy
		if not words then
			return
		end
		ui.clipboard.write(words)
		set_copied(true)
		if stop then
			stop()
		end
		stop = ui.after(1200, function()
			stop = nil
			set_copied(false)
		end)
	end
	local focused = ui.use_state(0)
	local function focus() focused:add(1) end
	local function blur() focused:set(math.max(0, focused:peek() - 1)) end
	local function visible(): boolean return hovered() or open:get() or focused:get() > 0 end
	return ui.row {
		on_visible = function(visible: boolean)
			if not visible then open:set(false) end
		end,
		w_full = true,
		h = LANE,
		pt = ui.raw(LANE_TOP, "Zeron's 8 over the lane's 24-point line"),
		items = "center",
		justify = if mine then "end" else "start",
		selectable = false,
		ui.presence(function(): string?
			local now = row:get()
			return if (now.at or now.copy or (now.branches and branch)) and not now.streaming then "shown" else nil
		end, function(): Node
			return ui.row {
				class = "message-actions",
				opacity = motion.tween(ui.computed(function(): number return if visible() then 1 else 0 end), motion.hover()),
				gap = "$space.2",
				items = "center",
				ui.text {
					function(): string
						return if visible() then row:get().at or "" else ""
					end,
					text_size = "$font.size.sm",
					color = "$text.secondary",
					opacity = ui.raw(0.55, "Zeron's timestamp: the muted ink at 55%"),
				},
				ui.show(
					function(): boolean
						return row:get().copy ~= nil
					end,
					ui.button {
						label = locale.t("ds.transcript.copy_message"),
						tooltip = locale.s("ds.transcript.copy_message"),
						w = 24,
						h = 24,
						p = 0,
						items = "center",
						justify = "center",
						rounded = "$radius.md",
						bg = "#00000000",
						color = "$text.secondary",
						hover = { bg = "$zeron.secondary.bg" },
						active = { bg = "$zeron.secondary.hover" },
						focus_on_press = false, focus = control.ring, on_focus = focus, on_blur = blur,
						cursor = "pointer",
						on_click = copy,
						Icon {
							name = function()
								return if is_copied() then "check" else "copy"
							end,
							size = 14,
						},
					}
				),
				if add then ui.show(function(): boolean
					local now = row:get()
					return now.role == "assistant" and not now.streaming and now.copy ~= nil and (can_add == nil or can_add())
				end, function(): Node return ui.button {
					label = locale.t("ds.transcript.add_to_chat"),
					tooltip = locale.s("ds.transcript.add_to_chat"),
					w = 24, h = 24, p = 0,
					items = "center", justify = "center",
					rounded = "$radius.md", bg = "#00000000", color = "$text.secondary",
					hover = { bg = "$zeron.secondary.bg" }, active = { bg = "$zeron.secondary.hover" },
					focus_on_press = false, focus = control.ring, on_focus = focus, on_blur = blur, cursor = "pointer",
					on_click = function()
						local on_add = add
						if on_add then on_add(row:peek()) end
					end,
					Icon { name = "chat-add", size = 14 },
				} end) else nil,
				if branch then ui.show(function(): boolean
					return row:get().branches == true and (offered == nil or offered())
				end, function(): Node return ui.menu(Menu.panel {
					open = open,
					w = "$zeron.menu.width",
					placement = { side = "bottom", align = "start", offset = 4 },
					anchor = ui.button {
						label = locale.t("ds.transcript.more"),
						tooltip = locale.s("ds.transcript.more"),
						w = 24, h = 24, p = 0,
						items = "center", justify = "center",
						rounded = "$radius.md", bg = "#00000000", color = "$text.secondary",
						hover = { bg = "$zeron.secondary.bg" }, active = { bg = "$zeron.secondary.hover" },
						focus_on_press = false, focus = control.ring, on_focus = focus, on_blur = blur, cursor = "pointer",
						on_click = function() open:set(not open:peek()) end,
						Icon { name = "more-horizontal", size = 14 },
					},
					Menu.Group {
						-- Menu.Row fixes disabled and description when it is made.
						ui.presence(function(): string
							return if locked then locked() or "" else ""
						end, function(reason: string): Node
							return Menu.Row {
								role = "menuitem",
								label = locale.t("ds.transcript.branch"),
								icon = "git-branch",
								disabled = reason ~= "",
								description = if reason ~= "" then reason else nil,
								on_click = function()
									if (offered and not offered()) or (locked and locked()) then return end
									open:set(false)
									local on_branch = branch
									if on_branch then on_branch(row:peek()) end
								end,
							}
						end),
					},
				}) end) else nil,
				ui.row { hook = "chat.message.actions", gap = "$space.2", items = "center" },
			}
		end, { enter = { opacity = { 0, 1 }, duration = 150 } }),
	}
end

local function switch_side(name: string?, mark: Mark.Name?): Node
	return ui.row {
		gap = ui.raw(5, "Zeron's caption mark-to-name gap"),
		items = "center",
		min_w = 0,
		if mark then ui.div { aria_hidden = true, Mark { name = mark, size = 14, bare = true } } else nil,
		ui.text { name or "", literal = true, truncate = true, weight = "$font.weight.medium" },
	}
end

local function seam(m: Message): Node
	if m.role == "origin" then
		local label = locale.t("ds.transcript.branched_from", { title = m.from or "?" })
		return ui.row {
			role = "group", label = label,
			w_full = true, min_w = 0, justify = "end", items = "center",
			gap = "$space.2", text_size = "$font.size.md", color = "$text.secondary",
			selectable = false,
			Icon { name = "git-branch", size = 12 },
			ui.text { label, min_w = 0, truncate = true },
		}
	end
	return ui.row {
		role = "group",
		label = locale.t("ds.transcript.switched", { from = m.from or "?", to = m.to or "?" }),
		w_full = true,
		justify = "end",
		ui.row {
			gap = ui.raw(6, "Zeron's caption gap"),
			items = "center",
			min_w = 0,
			text_size = "$font.size.md",
			color = "$text.secondary",
			selectable = false,
			switch_side(m.from, m.from_mark),
			ui.div {
				aria_hidden = true,
				opacity = ui.raw(0.7, "Zeron's caption arrow, fainter than its names"),
				Icon { name = "arrow-right", size = 12 },
			},
			switch_side(m.to, m.to_mark),
		},
	}
end

type Listed = { title: string, mark: Mark.Name?, status: string?, detail: string? }
type ChatOf = ((id: string) -> Listed?)?
type OpenChat = ((chat: string, title: string) -> ())?

local function standing_note(rows: { Delegation.Row }): string?
	local running, asks = 0, 0
	for _, r in rows do
		if r.state == "input" or r.state == "approval" then
			asks += 1
		elseif r.state == "working" or r.state == "waiting" or r.state == "connecting" then
			running += 1
		end
	end
	if asks > 0 then
		return locale.s("ds.transcript.delegated.need_you", { n = asks })
	elseif running > 0 then
		return locale.s("ds.transcript.delegated.running", { n = running })
	end
	return nil
end

local DELEGATED: { [string]: { string } } = {
	subagents = { "ds.transcript.delegated.delegating", "ds.transcript.delegated.delegated" },
	chats = { "ds.transcript.delegated.starting", "ds.transcript.delegated.started" },
	message = { "ds.transcript.delegated.messaging", "ds.transcript.delegated.messaged" },
}
local function handed_state(t: Handed, live: Listed?): Delegation.Standing
	if t.failed then
		return "failed"
	elseif not live then
		return if t.pending then "connecting" else "gone"
	end
	local st = live.status
	if st == nil or st == "done" then
		return "done"
	elseif st == "limited" or st == "plan" or st == "woke" then
		return "working"
	end
	return st :: any
end
local function delegated_row(now: () -> Block, chat_of: ChatOf, open: OpenChat): Node
	local rows = ui.computed(function(): { Delegation.Row }
		local out: { Delegation.Row } = {}
		for i, t in now().tasks or {} do
			local live = if chat_of and t.chat then chat_of(t.chat) else nil
			table.insert(out, {
				id = tostring(i),
				title = (live and live.title) or t.title or locale.s("ds.transcript.delegated.untitled"),
				agent = (live and live.mark) or t.agent,
				state = handed_state(t, live),
				detail = live and live.detail,
				chat = if live then t.chat else nil,
			})
		end
		return out
	end)
	return Delegation.Delegation {
		key = now().id,
		hook = "chat.message.delegated",
		class = "delegated",
		said = function(): string
			local b = now()
			local words = DELEGATED[b.what or "subagents"] or DELEGATED.subagents
			return locale.s(words[if b.live then 1 else 2], { n = #(b.tasks or {}) })
		end,
		note = function(): string?
			local b = now()
			return if b.live or b.what == "message" then nil else standing_note(rows:get())
		end,
		rows = function(): { Delegation.Row }
			return rows:get()
		end,
		on_open = open,
	}
end

local function sender_line(m: Message, props: Props): Node
	local from = m.sender :: { chat: string, title: string }
	local function now(): { title: string, mark: Mark.Name? }?
		return if props.chat_of then props.chat_of(from.chat) else nil
	end
	return ui.presence(function(): string
		local c = now()
		return if c then `known:{c.mark or ""}` else "unknown"
	end, function(kind: string): Node
		local known = kind ~= "unknown"
		local c = now()
		local mark = if c then c.mark else nil
		local line: { [any]: any } = {
			gap = ui.raw(6, "Zeron's caption gap"),
			items = "center",
			min_w = 0,
			max_w = "80%",
			text_size = "$font.size.md",
			color = "$text.secondary",
			selectable = false,
			ui.text { locale.t("ds.transcript.message_from"), shrink = 0 },
			ui.row {
				gap = ui.raw(5, "Zeron's caption mark-to-name gap"),
				items = "center",
				min_w = 0,
				ui.div {
					aria_hidden = true,
					if mark then Mark { name = mark, size = 14, bare = true } else Icon { name = "chat-round-line", size = 14 },
				},
				ui.text {
					function(): string
						local live = now()
						return if live then live.title else from.title
					end,
					literal = true,
					truncate = true,
					weight = "$font.weight.medium",
				},
			},
		}
		if known then
			line.label = function(): string
				local live = now()
				return `{locale.s("ds.transcript.message_from")} {if live then live.title else from.title}`
			end
			line.cursor = "pointer"
			line.h, line.px, line.py, line.bg = "auto" :: any, 0, 0, "#00000000"
			line.hover = { color = "$text.primary" }
			line.active = { color = "$text.primary" }
			line.on_click = function()
				if props.open_sender then
					local live = now()
					props.open_sender(from.chat, if live then live.title else from.title)
				elseif props.open_link then
					props.open_link(`zeron-chat:{from.chat}`)
				end
			end
			return ui.row { w_full = true, justify = "end", ui.button(line) }
		end
		return ui.row { w_full = true, justify = "end", ui.row(line) }
	end, { w_full = true, pb = ui.raw(6, "Zeron's USER_CAPTION_GAP") })
end

local function seed_of(id: string): number
	local n = 0
	for i = 1, #id do
		n = (n * 31 + string.byte(id, i)) % 9973
	end
	return n
end

-- (`step`: said as a setup step's tool row, `summary` its group's line.)
export type TurnLine = { text: string, spinner: boolean?, step: string?, summary: string? }

-- The line said in a working word's place: a ring while it's still on its
-- way, then its words, in the working word's quiet ink.
local function turn_line(line: () -> TurnLine?): Node
	return ui.row {
		gap = "$space.2",
		items = "center",
		role = "status",
		ui.show(function(): boolean
			local l = line()
			return l ~= nil and l.spinner == true
		end, status.StatusIcon { kind = "working", size = 14 }),
		ui.text {
			function(): string
				local l = line()
				return if l then l.text else ""
			end,
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.tertiary",
		},
	}
end

-- Under a person's newest prompt while its reply hasn't begun, in that
-- reply's place: "Sending…" while it is on its way, then the turn's working
-- word and clock, as Zeron's working trailer (transcript.rs); not
-- delivered, a line to send it again. The reply's own row takes over once
-- it comes.
local function waiting_line(row: State<Message>, on_retry: ((id: string) -> ())?, turn_state: ((m: Message, sending: boolean) -> TurnLine?)?): Node
	local function said(): TurnLine?
		local m = row:get()
		return if turn_state and m.waiting and m.waiting ~= "failed" then turn_state(m, m.waiting == "sending") else nil
	end
	return ui.presence(function(): string?
		local w = row:get().waiting
		if w == "failed" then
			return "failed"
		end
		local s = if w then said() else nil
		return if s and s.step then "step" elseif s then "said" elseif w then "waiting" else nil
	end, function(kind: string): Node
		if kind == "said" then
			return ui.row { w_full = true, mt = "$space.4", turn_line(said) }
		end
		if kind == "step" then
			local id = row:peek().id
			return ui.column {
				w_full = true,
				mt = "$space.4",
				Activity {
					key = `{id}.cloud-setup:g:{id}.cloud-machine`,
					live = function(): boolean
						return true
					end,
					tools = function(): { Tool }
						local s = said()
						return {
							{
								id = `{id}.cloud-machine`,
								kind = "cloud",
								verb = if s then s.text else "",
							} :: Tool,
						}
					end,
					summary = function(): string?
						local s = said()
						return s and s.summary
					end,
				},
			}
		end
		if kind == "failed" then
			local function reason(): string?
				local m = row:get()
				local why = m.send_error
				return if m.waiting == "failed" and why and string.find(why, "%S") then why else nil
			end
			return ui.column {
				w_full = true,
				mt = "$space.4",
				ui.button {
					label = locale.t("ds.transcript.not_delivered"),
					self = "start",
					p = 0,
					bg = "#00000000",
					active = { bg = "#00000000" },
					hover = { bg = "#00000000", underline = true },
					cursor = "pointer",
					selectable = false,
					text_size = "$font.size.sm",
					color = "$danger",
					on_click = function()
						if on_retry then
							on_retry(row:peek().id)
						end
					end,
					on_press = function() end,
					on_release = function() end,
					locale.t("ds.transcript.not_delivered"),
				},
				ui.presence(function(): boolean
					return reason() ~= nil
				end, function(): Node
					return ui.text {
						function(): string return reason() or "" end,
						literal = true,
						w_full = true,
						wrap = true,
						text_size = "$font.size.sm",
						color = "$text.secondary",
					}
				end, { w_full = true }),
			}
		end
		return ui.row {
			w_full = true,
			mt = "$space.4",
			Working {
				since = function(): number
					return row:get().since or ui.now() / 1000
				end,
				sending = function(): boolean
					return row:get().waiting == "sending"
				end,
				seed = seed_of(row:peek().id),
			},
		}
	end, { w_full = true, exit = { opacity = 0, duration = 120 } })
end

local BLOCKS: { [string]: { [Ref]: boolean } } = {}
local function track(id: string): (block: Ref) -> () -> ()
	return function(block: Ref): () -> ()
		local set = BLOCKS[id]
		if not set then
			set = {}
			BLOCKS[id] = set
		end
		set[block] = true
		return function()
			local now = BLOCKS[id]
			if now then
				now[block] = nil
				if next(now) == nil then
					BLOCKS[id] = nil
				end
			end
		end
	end
end

-- Where a reply's words are windowed: the transcript's list and its scroll
-- (Markdown's `window`), so a long reply builds only what's near the view.
-- (And the pictures its replies show: Props' `pictures`.)
-- (`at_end`: whether the list rests at its end, the end then what it holds.)
type View = {
	on_branch: ((m: Message) -> ())?,
	branch_locked: (() -> string?)?,
	branch_offered: (() -> boolean)?,
	on_add_to_chat: ((m: Message) -> ())?,
	can_add_to_chat: (() -> boolean)?,
	turn_state: ((m: Message, sending: boolean) -> TurnLine?)?,
	view: Ref,
	offset: State<number>,
	at_end: State<boolean>?,
	row: Ref?,
	pictures: ReplyPicture.Pictures?,
	shown_pictures: ReplyPicture.Pictures?,
	open: ((target: string) -> ())?,
	owner: (string | () -> string?)?,
	web_panel: (string | () -> string?)?,
	link_menu: ((target: string) -> Markdown.LinkMenu?)?,
	link_chip: ((target: string, label: string?) -> Markdown.LinkChip?)?,
	code: Markdown.Code?,
	busy: (() -> string)?,
	open_path: ((target: string) -> ())?,
	path_menu: ((target: string) -> Markdown.LinkMenu?)?,
	path_tip: ((target: string) -> any?)?,
	file_link: ((target: string) -> boolean)?,
	file_cards: Markdown.FileCards?,
	open_subagent: ((sub: any) -> ())?,
	chat_of: ((id: string) -> { title: string, mark: Mark.Name?, status: string?, detail: string? }?)?,
	open_chat: ((chat: string, title: string) -> ())?,
	find: ((key: string) -> any)?,
}

local function session_of(chat: string?): any
	if not chat then
		return nil
	end
	for _, c in sessions.now:peek().chats or {} do
		if c.id == chat then
			return c
		end
	end
	return nil
end

local function reply_links(props: Props, id: string): any
	local own = if props.link_reply then props.link_reply(id) else nil
	local cards = props.file_cards
	local link = props.file_link
	if not cards and props.session then
		cards = FileCards.for_chat(function(): string?
			return (props.session :: State<string?>):get()
		end, function(): boolean
			return false
		end)
	end
	if not link and props.session then
		link = function(target: string): boolean
			local s = session_of((props.session :: State<string?>):peek())
			return FileLinks.resolve(target, if s then s.cwd else nil) ~= nil
		end
	end
	if own then
		own.file_link = own.file_link or link
		own.file_cards = own.file_cards or cards
		return own
	end
	return {
		open = props.open_link,
		owner_of = props.link_owner,
		web_owner = props.link_panel,
		link_menu = props.link_menu,
		link_chip = props.link_chip,
		file_link = link,
		file_cards = cards,
		code = props.link_code,
		busy = props.link_busy,
		open_path = props.open_path,
		path_menu = props.path_menu,
		path_tip = props.path_tip,
	}
end

local function thought_of(m: Message, now: () -> Message, draft: State<Draft>?): Activity.Writing
	return {
		words = function(id: string): string?
			if not (draft and now().streaming) then
				return nil
			end
			local d = draft:get()
			return if d.id == m.id and d.thought == id then d.thought_text else nil
		end,
		seeded = function(): boolean
			return ui.now() - opened_at < 300
		end,
	}
end

local RUN = 8
local RUN_MOST = 8
local RUN_OVERSCAN = 800
local LONG_REPLY = 12
local OPENING_VIEW = 1000
local KEPT_RUNS = 8192
local function kept_runs<T>(): { get: (string) -> T?, set: (string, T) -> () }
	local now: { [string]: T }, older: { [string]: T }, count = {}, {}, 0
	local function set(k: string, value: T)
		if now[k] == nil then
			if count >= KEPT_RUNS then
				now, older, count = {}, now, 0
			end
			count += 1
		end
		now[k] = value
	end
	return {
		get = function(k: string): T?
			local value = now[k]
			if value == nil then
				value = older[k]
				if value ~= nil then
					set(k, value)
				end
			end
			return value
		end,
		set = set,
	}
end
local RUN_HEIGHTS = kept_runs() :: { get: (string) -> number?, set: (string, number) -> () }
local RUN_NEAR = kept_runs() :: { get: (string) -> boolean?, set: (string, boolean) -> () }

local function guess_block(b: Block): number
	if b.kind == "text" then
		local h, chars, code, fenced = 0, 0, 0, false
		local function paragraph()
			if chars > 0 then
				h += math.ceil(chars / 85) * 24 + 16
				chars = 0
			end
		end
		for line in string.gmatch((b.text or "") .. "\n", "(.-)\n") do
			if string.match(line, "^%s*```") then
				if fenced then
					h += code * 19 + 56 + 16
					code = 0
				else
					paragraph()
				end
				fenced = not fenced
			elseif fenced then
				code += 1
			elseif string.match(line, "^%s*$") then
				paragraph()
			else
				chars += #line + 1
			end
		end
		paragraph()
		return math.max(24, h - 16)
	elseif b.kind == "tools" or b.kind == "work" then
		return if b.live then 26 * math.max(1, #(b.tools or {})) else 26
	elseif b.kind == "delegated" then
		return tree_line.TREE.header + tree_line.TREE.row * #(b.tasks or {})
	end
	return 240
end
local function guess_run(blocks: { Block }): number
	local h = 0
	for _, b in blocks do
		h += guess_block(b) + 12
	end
	return math.max(0, h - 12)
end

local function run_blocks(id: string, key: string): { Block }
	local ok, list = pcall(ui.call_sync, "chat.reply_run", { id = id, key = key })
	return if ok and type(list) == "table" then list else {}
end
local function aside_blocks(id: string): { Block }
	local ok, list = pcall(ui.call_sync, "chat.reply_blocks", id)
	return if ok and type(list) == "table" then list else {}
end

local function blocks_of(list: () -> { Block }, m: Message, now: () -> Message, draft: State<Draft>?, view: View?, aside: boolean?, sub_key: string?): Node
	local active_part = if draft
		then ui.computed(function(): string?
			if not now().streaming then
				return nil
			end
			local d = draft:get()
			return if d.id == m.id then d.part else nil
		end)
		else nil
	local function block(b: Block, brow: State<Block>): Node
		if b.kind == "tools" or b.kind == "work" then
			local function only_tool_group(): Block?
				local children = brow:get().blocks
				return if children and #children == 1 and children[1].kind == "tools" then children[1] else nil
			end
			local function activity(nested: boolean): Node
				return Activity {
					key = `{m.id}:{b.id}`,
					open_subagent = if view then view.open_subagent else nil,
					open_path = if view then (view.open_path or view.open) else nil,
					path_menu = if view then view.path_menu else nil,
					path_tip = if view then view.path_tip else nil,
					pictures = if view then view.shown_pictures else nil,
					window = if view
						then { key = `{m.id}:{b.id}`, view = view.view, offset = view.offset, at_end = view.at_end, row = view.row }
						else nil,
					thought = thought_of(m, now, draft),
					tools = function()
						local group = if b.kind == "work" and not nested then only_tool_group() else nil
						return (group or brow:get()).tools or {}
					end,
					live = function()
						return brow:get().live == true
					end,
					summary = function()
						return brow:get().summary
					end,
					body = if nested
						then function(): Node
							return ui.column {
								w_full = true,
								pt = "$space.2",
								blocks_of(function(): { Block }
									return brow:get().blocks or {}
								end, m, now, draft, view),
							}
						end
						else nil,
				}
			end
			if b.kind == "work" then
				return ui.presence(function(): string
					return if only_tool_group() then "tools" else "nested"
				end, function(mode: string): Node
					return activity(mode == "nested")
				end, { w_full = true })
			end
			return activity(false)
		end
		if b.kind == "delegated" then
			return delegated_row(function(): Block
				return brow:get()
			end, if view then view.chat_of else nil, if view then view.open_chat else nil)
		end
		if b.kind == "visual" then
			return Visual { id = b.id, path = b.path, source = b.source, title = b.title, device = b.device }
		end
		if b.kind == "images" and view and view.shown_pictures then
			local shown = view.shown_pictures :: ReplyPicture.Pictures
			local group = `reply:{m.id}`
			local function entries(): { ReplyPicture.Entry }
				local out = {}
				for _, it in brow:get().images or {} do
					table.insert(out, { src = it.path, alt = it.name or "" })
				end
				return out
			end
			return ui.presence(function(): string
				return if #(brow:get().images or {}) > 1 then "run" else "one"
			end, function(kind: string): Node
				if kind == "run" then
					return ReplyPicture.Run { pictures = shown, items = entries, group = group, set = entries }
				end
				local first = entries()[1] or { src = "", alt = "" }
				return ReplyPicture.Single { pictures = shown, src = first.src, alt = first.alt, group = group, set = entries }
			end, { w_full = true, min_w = 0 })
		end
		if b.kind == "display_failed" then
			local tool = (b :: any).tool
			return ReplyPicture.Line {
				icon = if tool == "visual" then "widget" else "gallery",
				words = locale.s(if tool == "visual"
					then "ds.transcript.visual_failed"
					elseif tool == "image" then "ds.transcript.image_failed"
					else "ds.transcript.display_failed"),
				reason = ReplyPicture.plain(b.text),
			}
		end
		local function words(): string
			if active_part and active_part:get() == b.id and draft then
				local d = draft:get()
				if d.part_text then
					return d.part_text
				end
			end
			return brow:get().text or ""
		end
		local streaming = now().streaming == true
		return Markdown {
			text = words,
			key = if streaming then `reply:{m.id}:{b.id}` else nil,
			veil = streaming,
			veil_seed = ui.now() - opened_at < 300,
			track = track(m.id),
			window = if view
				then {
					key = `{m.id}:{b.id}`,
					view = view.view,
					offset = view.offset,
					live = function(): boolean
						return now().streaming == true
					end,
					at_end = view.at_end,
					row = view.row,
				}
				else nil,
			pictures = if view then view.pictures else nil,
			open = if view then view.open else nil,
			owner = if view then view.owner else nil,
			web_panel = if view then view.web_panel else nil,
			link_menu = if view then view.link_menu else nil,
			link_chip = if view then view.link_chip else nil,
			file_link = if view then view.file_link else nil,
			file_cards = if view then view.file_cards else nil,
			code = if view then view.code else nil,
			settled = function(): boolean
				return now().streaming ~= true
			end,
			busy = if view then view.busy else nil,
			find = if view and view.find then view.find(`{m.id}:{b.id}`) else nil,
			group = `reply:{m.id}`,
		}
	end
	local function key(b: Block): string
		return b.id
	end
	if aside and not view then
		list = function(): { Block }
			local _ = now().runs
			return aside_blocks(m.id)
		end
	end
	if not view or (not aside and not sub_key and #(m.blocks or {}) <= LONG_REPLY and not m.streaming) then
		return ui.each(ui.computed(list), function(b: Block, _i: number, brow: State<Block>): Node
			return block(b, brow)
		end, { key = key, w_full = true, gap = "$space.3" })
	end
	local w = view :: View
	local starts: { [string]: boolean } = {}
	local function starts_run(id: string): boolean
		local yes = starts[id]
		if yes == nil then
			local h = 0
			for i = 1, #id do
				h = (h * 31 + string.byte(id, i)) % 1000003
			end
			yes = h % RUN == 0
			starts[id] = yes
		end
		return yes
	end
	type Run = { key: string, blocks: { Block }?, guess: number?, sum: string?, n: number? }
	local made: { [string]: Run } = {}
	local fetched: { [string]: { sum: string?, blocks: { Block } } } = {}
	local function blocks_in(run: Run): { Block }
		if run.blocks ~= nil then
			return run.blocks :: { Block }
		end
		local got = fetched[run.key]
		if got == nil or got.sum ~= run.sum then
			got = { sum = run.sum, blocks = run_blocks(m.id, run.key) }
			fetched[run.key] = got
		end
		return got.blocks
	end
	local function guess_of(run: Run): number
		return run.guess or guess_run(run.blocks or {})
	end
	local reach: { [string]: boolean } = {}
	local runs = ui.computed(function(): { Run }
		local out: { Run } = {}
		local now_made: { [string]: Run } = {}
		if aside then
			for _, r in now().runs or {} do
				local was = made[r.key]
				local run = if was and was.sum == r.sum and was.n == r.n
					then was
					else { key = r.key, guess = r.guess, sum = r.sum, n = r.n }
				table.insert(out, run)
				now_made[r.key] = run
			end
		end
		local all = if aside then {} else list()
		local function take(from: number, to: number)
			local first = all[from].id
			local was = made[first]
			local same = was ~= nil and #was.blocks == to - from + 1
			if same then
				for i = from, to do
					if (was :: Run).blocks[i - from + 1] ~= all[i] then
						same = false
						break
					end
				end
			end
			local run = if same then was :: Run else { key = first, blocks = table.move(all, from, to, 1, {}) }
			table.insert(out, run)
			now_made[first] = run
		end
		local from = 1
		for i = 2, if aside then 0 else #all do
			if i - from >= RUN_MOST or starts_run(all[i].id) then
				take(from, i - 1)
				from = i
			end
		end
		if not aside and #all >= from then
			take(from, #all)
		end
		made = now_made
		reach = {}
		local fill_end = not sub_key or (w.at_end ~= nil and w.at_end:peek() == true)
		if fill_end then
			local list_el = w.view:peek()
			local opening = (if list_el and list_el.height and list_el.height > 0 then list_el.height else OPENING_VIEW) + RUN_OVERSCAN
			local h = 0
			for i = #out, 1, -1 do
				if h > opening then
					break
				end
				reach[out[i].key] = true
				local rk = if sub_key then `{m.id}:sub:{out[i].key}` else `{m.id}:{out[i].key}`
				h += RUN_HEIGHTS.get(rk) or guess_of(out[i])
			end
		end
		return out
	end)
	local found = if w.find then w.find("") else nil
	local function current_key(): string?
		local c = if found then found.current() else nil
		return if c then c.key else nil
	end
	local judges: { [string]: () -> () } = {}
	ui.effect(function()
		current_key()
		local _ = now().streaming
		for _, judge in judges do
			judge()
		end
	end)
	return ui.each(runs, function(run: Run, _i: number, row: State<any>): Node
		local k = if sub_key then `{m.id}:sub:{run.key}` else `{m.id}:{run.key}`
		local was_near = RUN_NEAR.get(k)
		local near = ui.use_state(was_near == true or reach[run.key] == true)
		local held = ui.use_state(RUN_HEIGHTS.get(k) or guess_of(run))
		local r = ui.ref()
		local returning = false
		local seen: boolean? = nil
		local flips = 0
		local flip_reset = false
		local latched = ui.use_state(false)
		local latched_off, latched_vw, latched_vh = 0, 0, 0
		local viewport_moved = false
		local function judge()
			if seen == nil then
				return
			end
			local all = runs:peek()
			local live = now().streaming == true and #all > 0 and all[#all].key == run.key
			local c = current_key()
			local holds = false
			if c and aside and string.sub(c, 1, #m.id + 1) == `{m.id}:` then
				local ok, at = pcall(ui.call_sync, "chat.reply_run_of", { id = m.id, block = string.sub(c, #m.id + 2) })
				holds = ok and at == run.key
			elseif c and not aside then
				for _, b in row:peek().blocks do
					if c == `{m.id}:{b.id}` then
						holds = true
						break
					end
				end
			end
			local raw_shows = live or holds or seen :: boolean
			local shows = raw_shows
			if near:peek() ~= shows then
				flips += 1
				if not flip_reset then
					flip_reset = true
					ui.after(0, function()
						flips = 0
						flip_reset = false
						if latched:peek() then
							local recheck = viewport_moved
							viewport_moved = false
							latched_off = w.offset:peek()
							latched_vw = w.view.width or 0
							latched_vh = w.view.height or 0
							if recheck and seen == false then
								latched:set(false)
								judge()
							end
						else
							viewport_moved = false
						end
					end)
				end
				if flips >= 6 then
					shows = true
					if not raw_shows then
						latched_off = w.offset:peek()
						latched_vw = w.view.width or 0
						latched_vh = w.view.height or 0
						viewport_moved = false
						if not latched:peek() then
							latched:set(true)
						end
					end
				end
			end
			if raw_shows and latched:peek() then
				viewport_moved = false
				latched:set(false)
			end
			if RUN_NEAR.get(k) ~= shows then
				RUN_NEAR.set(k, shows)
			end
			if near:peek() ~= shows then
				returning = shows
				near:set(shows)
			end
		end
		ui.effect(function()
			if not latched:get() then
				return
			end
			local off = w.offset:get()
			local vw, vh = w.view.width or 0, w.view.height or 0
			local resized = math.abs(vw - latched_vw) >= 0.5 or math.abs(vh - latched_vh) >= 0.5
			local scrolled = math.abs(off - latched_off) >= 0.5
			if resized or scrolled then
				if flips == 0 then
					viewport_moved = false
					latched:set(false)
					judge()
				elseif resized then
					viewport_moved = true
				end
			end
		end)
		local Blocks = ui.component(function(_: {}): Node
			if aside then
				return blocks_of(function(): { Block }
					return blocks_in(row:get())
				end, m, now, draft, view, false, run.key)
			end
			return ui.each(ui.computed(function(): { Block }
				return row:get().blocks
			end), function(b: Block, _j: number, brow: State<Block>): Node
				return block(b, brow)
			end, { key = key, w_full = true, gap = "$space.3" })
		end)
		judges[run.key] = judge
		ui.on_cleanup(function()
			if judges[run.key] == judge then
				judges[run.key] = nil
			end
		end)
		return ui.div {
			ref = r,
			w_full = true,
			min_w = 0,
			visible_margin = RUN_OVERSCAN,
			on_visible = function(visible: boolean)
				if seen == nil and not visible and near:peek() then
					seen = false
					return
				end
				seen = visible
				judge()
			end,
			on_resize = function(size: { w: number, h: number })
				local before = held:peek()
				local back = returning
				returning = false
				local last_height = RUN_HEIGHTS.get(k)
				if last_height == nil or math.abs(size.h - last_height) >= 0.5 then
					RUN_HEIGHTS.set(k, size.h)
				end
				if math.abs(size.h - before) < 0.5 then
					return
				end
				held:set(size.h)
				if aside or not back or (w.at_end and w.at_end:peek()) then
					return
				end
				local el, list_el = r:peek(), w.view:peek()
				local outer = if w.row then w.row:peek() else nil
				local row_above = outer ~= nil
					and list_el ~= nil
					and outer.y ~= nil
					and outer.height ~= nil
					and list_el.y ~= nil
					and (outer.y :: number) + (outer.height :: number) <= (list_el.y :: number)
				if el and list_el and el.y and list_el.y and (el.y :: number) < (list_el.y :: number) and not row_above then
					w.offset:set(math.max(0, w.offset:peek() + size.h - before))
				end
			end,
			min_h = function(): number
				return if near:get() then 0 else held:get()
			end,
			ui.show(near, Blocks {}),
		}
	end, {
		key = function(run: Run): string
			return run.key
		end,
		w_full = true,
		gap = "$space.3",
	})
end

local function reply(
	m: Message,
	row: State<Message>,
	draft: State<Draft>?,
	hovered: () -> boolean,
	compact: (() -> boolean)?,
	view: View?
): Node
	local function now(): Message
		return row:get()
	end
	local function text(): string
		local n = now()
		if n.streaming and draft then
			local d = draft:get()
			if d.id == m.id then
				return d.text
			end
		end
		return n.text
	end
	return ui.column {
		role = "article",
		label = locale.t("ds.transcript.reply"),
		hook = "chat.message.reply",
		class = "message message-assistant",
		provide = { message = m.id },
		w_full = true,
		gap = "$space.3",
		if m.runs ~= nil or (m.blocks ~= nil and m.streaming)
			then ui.presence(function(): string
				local n = now()
				if compact and compact() and n.compact then
					return "compact"
				end
				return if n.runs ~= nil then "runs" else "blocks"
			end, function(kind: string): Node
				return blocks_of(function(): { Block }
					local n = now()
					if kind == "compact" then
						return n.compact or {}
					end
					return n.blocks or {}
				end, m, now, draft, view, kind == "runs")
			end, { w_full = true, min_w = 0 })
			elseif m.blocks ~= nil
			then blocks_of(function(): { Block }
				local n = now()
				if compact and compact() and n.compact then
					return n.compact
				end
				return n.blocks or {}
			end, m, now, draft, view)
			else ui.show(
			function()
				local tools = now().tools
				return tools ~= nil and #tools > 0
			end,
			Activity {
				key = m.id,
				open_subagent = if view then view.open_subagent else nil,
				open_path = if view then (view.open_path or view.open) else nil,
				path_menu = if view then view.path_menu else nil,
				path_tip = if view then view.path_tip else nil,
				pictures = if view then view.shown_pictures else nil,
				thought = thought_of(m, now, draft),
				tools = function()
					return now().tools or {}
				end,
				live = function()
					return now().streaming == true and text() == ""
				end,
				worked = function()
					return now().worked
				end,
			}
		),
		if m.blocks ~= nil or m.runs ~= nil then nil else Markdown {
			text = text,
			key = if row:peek().streaming == true then `reply:{m.id}` else nil,
			veil = row:peek().streaming == true,
			veil_seed = ui.now() - opened_at < 300,
			pictures = if view then view.pictures else nil,
			open = if view then view.open else nil,
			owner = if view then view.owner else nil,
			web_panel = if view then view.web_panel else nil,
			link_menu = if view then view.link_menu else nil,
			link_chip = if view then view.link_chip else nil,
			file_link = if view then view.file_link else nil,
			file_cards = if view then view.file_cards else nil,
			code = if view then view.code else nil,
			settled = function(): boolean
				return row:get().streaming ~= true
			end,
			busy = if view then view.busy else nil,
			find = if view and view.find then view.find(`{m.id}:r`) else nil,
			group = `reply:{m.id}`,
			track = track(m.id),
		},
		ui.overlay {
			w_full = true,
			h = LANE,
			mt = ui.raw(-12, "the lane sits under the text, not a block gap below it"),
			ui.presence(function()
				if not now().streaming then
					return nil
				end
				local said = view and view.turn_state and view.turn_state(now(), false)
				return if said then "said" else "working"
			end, function(kind: string)
				if kind == "said" then
					return ui.column {
						mt = ui.raw(8, "the block gap less the indicator's own line spacing"),
						turn_line(function(): TurnLine?
							return view and view.turn_state and view.turn_state(now(), false)
						end),
					}
				end
				return ui.column {
					mt = ui.raw(8, "the block gap less the indicator's own line spacing"),
					Working {
						since = function(): number
							local m = now()
							return m.turn_from or m.started or ui.now() / 1000
						end,
						seed = seed_of(m.id),
					},
				}
			end, { exit = { opacity = 0, duration = 160 } }),
			strip(m, row, hovered, if view then view.on_add_to_chat else nil, if view then view.can_add_to_chat else nil, if view then view.on_branch else nil, if view then view.branch_locked else nil, if view then view.branch_offered else nil),
		},
	}
end

local PAST_END = 1e9
local GLIDE_MS = 380
local GLIDE_CLEAR = 1
local LANDING_MS = 2000
local function to_end(list: Ref, offset: State<number>, rows: number)
	local el = list:peek()
	if el and rows > 0 then
		el:scroll_to_row(rows, { align = "end" })
	end
	offset:set(PAST_END)
end
local SENT = ui.state("transcript_sent_here", {} :: { [string]: boolean })
local function sent_here(id: string): boolean
	return SENT:get()[id] == true
end
local function mark_sent(id: string)
	if SENT:peek()[id] then
		return
	end
	local all = table.clone(SENT:peek())
	all[id] = true
	SENT:set(all)
end
local shown: (() -> ())? = nil
local sending: ((push: () -> (), landing: string?) -> ())? = nil
local named_shown: { [string]: () -> () } = {}
local named_sending: { [string]: (push: () -> (), landing: string?) -> () } = {}

local function Transcript(props: Props): Node
	opened_at = ui.now()
	local messages = props.messages
	local kept = if props.name then `.{props.name}` else ""
	local function foot(): number
		return if props.foot then props.foot() else 0
	end
	local function foot_target(): number
		return if props.foot_target then props.foot_target() else foot()
	end
	local offset = props.offset or ui.state(`transcript_offset{kept}`, 0)
	local list = props.ref or ui.ref()
	local at_end = ui.state(`transcript_at_end{kept}`, true)
	local find_for: ((key: string) -> any)? = nil
	local find = props.find
	if find then
		local f = find :: TranscriptFind
		local function reveal(block: Ref)
			local el, view = block:peek(), list:peek()
			if not el or not view or el.y == nil or view.y == nil or el.height == nil or view.height == nil then
				return
			end
			local top, h = view.y :: number, view.height :: number
			local y, bh = el.y :: number, el.height :: number
			local foot = if props.foot then props.foot() else 0
			if y >= top + 8 and y + math.min(bh, 120) <= top + h - foot - 8 then
				return
			end
			offset:set(math.max(0, offset:peek() + (y - top) - h / 3))
		end
		find_for = function(key: string): any
			return { key = key, query = f.query, current = f.current, reveal = reveal }
		end
	end
	local showing: string? = if props.session then props.session:peek() else nil
	local function was_at_end_of(id: string?): boolean
		local given: any = props.was_at_end
		if type(given) == "function" then
			local said = if id ~= nil then given(id) else nil
			return if said ~= nil then said else at_end:peek()
		end
		return if given ~= nil then given else at_end:peek()
	end
	local was_at_end = was_at_end_of(showing)
	local restoring = props.keep ~= nil and props.keep:peek() ~= nil and not was_at_end
	at_end:set(not restoring)
	local placing = ui.use_state(restoring)
	local here: { id: string, dy: number, index: number }? = nil
	local waiting: Anchor? = nil
	local writing = ui.computed(function(): boolean
		local n = messages:len()
		local last = if n > 0 then messages:at(n) else nil
		return last ~= nil and last.streaming == true
	end)
	local count = ui.computed(function(): number
		return messages:len()
	end)

	local sizes: { [string]: number } = {}
	local known, seen_n = 0, 0
	local sized = ui.state(`transcript_sized{kept}`, 0)
	local function size_row(id: string, h: number)
		local was = sizes[id]
		if was ~= nil and math.abs(was - h) < 0.5 then
			return
		end
		if was then
			known += h - was
		else
			known += h
			seen_n += 1
		end
		sizes[id] = h
		sized:set(sized:peek() + 1)
	end
	local function extent(): number
		sized:get()
		return known + math.max(0, count:get() - seen_n) * ESTIMATE
	end

	local pin = ui.state(`transcript_pin{kept}`, { id = "", h = 0 })
	local runways: { [string]: { need: () -> number, own: () -> number, outer_h: () -> number } } = {}
	local tops: { [string]: Ref } = {}
	local rows: { [string]: { outer: Ref, inner: Ref, index: State<number>, m: Message, state: State<Message> } } = {}

	local function switch_above_index(prompt_idx: number): Message?
		if prompt_idx <= 1 then
			return nil
		end
		local prev = messages:at(prompt_idx - 1)
		if prev and is_seam(prev) then
			return prev
		end
		return nil
	end
	local function switch_height_above(prompt_idx: number): number
		sized:get()
		local sw = switch_above_index(prompt_idx)
		if not sw then
			return 0
		end
		local mounted = rows[sw.id]
		if mounted and mounted.outer.height and mounted.outer.height > 0 then
			return mounted.outer.height
		end
		return sizes[sw.id] or 0
	end
	local function anchor_id_for(prompt_id: string): string
		local idx = messages:index_of("id", prompt_id)
		if idx then
			local sw = switch_above_index(idx)
			if sw then
				return sw.id
			end
		end
		return prompt_id
	end

	local function show_end()
		waiting = nil
		to_end(list, offset, count:peek())
	end
	if props.name then
		named_shown[props.name] = show_end
	else
		shown = show_end
	end
	local held = ui.state(`transcript_held{kept}`, { id = "", h = 0 })
	local gliding = ui.state(`transcript_gliding{kept}`, false)
	local glide: any = nil
	local freeze_at: number? = nil
	local freeze_budget = 0
	ui.effect(function()
		if not gliding:get() then
			return
		end
		local pin_off = freeze_at
		if pin_off == nil or freeze_budget <= 0 then
			return
		end
		local cur = offset:get()
		if cur > pin_off + 0.5 then
			freeze_budget -= 1
			offset:set(pin_off)
		end
	end)
	local glides = 0
	local shown_turn = 0
	local wheeled_at = -math.huge
	local glide_from: (push: () -> (), from: number, last: Message, r: any, landing: string?) -> ()
	local function send_here(push: () -> (), landing: string?)
		waiting = nil
		local n = count:peek()
		local from = offset:peek()
		local last = if n > 0 then messages:at(n) else nil
		local r = last and runways[last.id]
		if not at_end:peek() or not r or not last then
			push()
			to_end(list, offset, count:peek())
			return
		end
		if from < PAST_END / 2 then
			glide_from(push, from, last, r, landing)
			return
		end
		if glide then
			glide:pause()
			glide = nil
		end
		glides += 1
		local turn = glides
		local view = shown_turn
		gliding:set(true)
		local el = list:peek()
		if el then
			el:scroll_to_row(n, { align = "end" })
		end
		local tries = 0
		local function resolve_offset()
			if shown_turn ~= view then
				push()
				return
			end
			if glides ~= turn then
				return
			end
			local real = offset:peek()
			if real < PAST_END / 2 then
				glide_from(push, real, last :: Message, r, landing)
				return
			end
			tries += 1
			if tries >= 2 then
				local list_el = list:peek()
				local last_row = rows[(last :: Message).id]
				local last_el = last_row and last_row.outer:peek()
				if list_el and last_el and list_el.y ~= nil and list_el.height ~= nil and last_el.y ~= nil and last_el.height ~= nil then
					if (last_el.y :: number) + (last_el.height :: number) <= (list_el.y :: number) + (list_el.height :: number) + 1 then
						glide_from(push, 0, last :: Message, r, landing)
						return
					end
				end
			end
			if tries >= 6 then
				gliding:set(false)
				push()
				to_end(list, offset, count:peek())
				return
			end
			local list_now = list:peek()
			if list_now then
				list_now:scroll_to_row(count:peek(), { align = "end" })
			end
			ui.after(16, resolve_offset)
		end
		ui.after(16, resolve_offset)
	end
	if props.name then
		named_sending[props.name] = send_here
	else
		sending = send_here
	end
	glide_from = function(push: () -> (), from: number, last: Message, r: any, landing: string?)
		if glide then
			glide:pause()
			glide = nil
		end
		glides += 1
		local turn = glides
		local view = shown_turn
		local base_h = math.max(r.need(), r.outer_h())
		local start = math.max(0, from - GLIDE_CLEAR)
		freeze_at = start
		freeze_budget = 3
		ui.batch(function()
			gliding:set(true)
			held:set { id = last.id, h = base_h }
			offset:set(start)
		end)
		local function let_go()
			if shown_turn ~= view or glides ~= turn then
				return
			end
			freeze_at = nil
			freeze_budget = 0
			ui.batch(function()
				held:set { id = "", h = 0 }
				gliding:set(false)
			end)
			to_end(list, offset, count:peek())
		end
		local function rise(prompt: Message?)
			if not prompt then
				let_go()
				return
			end
			local prompt_id = prompt.id
			local rise_tries = 0
			local function start_rise()
				if shown_turn ~= view or glides ~= turn then
					return
				end
				local anchor_id = anchor_id_for(prompt_id)
				local row_el = tops[anchor_id] and tops[anchor_id]:peek()
				local list_el = list:peek()
				if not row_el or not list_el or row_el.y == nil or list_el.y == nil then
					rise_tries += 1
					if rise_tries >= 15 then
						let_go()
					else
						ui.after(16, start_rise)
					end
					return
				end
				freeze_at = nil
				freeze_budget = 0
				local cur_off = offset:peek()
				local target = cur_off + (row_el.y :: number) - (list_el.y :: number)
				local glide_start = math.min(cur_off, start)
				if target <= glide_start + 0.5 then
					local h = held:peek()
					local old = runways[h.id]
					local excess = if old then math.max(0, h.h - old.own()) else 0
					local landed_at = ui.now()
					ui.batch(function()
						held:set { id = "", h = 0 }
						gliding:set(false)
						offset:set(if old then math.max(0, target - excess) else PAST_END)
					end)
					local function verify_short()
						if shown_turn ~= view or glides ~= turn or wheeled_at >= landed_at then
							return
						end
						local a_id = anchor_id_for(prompt_id)
						local a_el = tops[a_id] and tops[a_id]:peek()
						local l_now = list:peek()
						if not a_el or not l_now or a_el.y == nil or l_now.y == nil then
							return
						end
						local delta = (a_el.y :: number) - (l_now.y :: number)
						if at_end:peek() and delta < 0 then
							return
						end
						if math.abs(delta) >= 0.5 then
							offset:set(math.max(0, offset:peek() + delta))
						end
					end
					ui.after(0, verify_short)
					ui.after(16, verify_short)
					return
				end
				glide = anime.animate(offset, {
					value = { glide_start, target },
					duration = motion.ms(GLIDE_MS),
					ease = "outQuad",
					onComplete = function()
						if shown_turn ~= view or glides ~= turn then
							return
						end
						local h = held:peek()
						local old = runways[h.id]
						local excess = if old then math.max(0, h.h - old.own()) else 0
						local live_target = offset:peek()
						local a_id = anchor_id_for(prompt_id)
						local a_el = tops[a_id] and tops[a_id]:peek()
						local l_el = list:peek()
						if a_el and l_el and a_el.y ~= nil and l_el.y ~= nil then
							local d = (a_el.y :: number) - (l_el.y :: number)
							if not (at_end:peek() and d < 0) then
								live_target = offset:peek() + d
							end
						end
						local landed_at = ui.now()
						ui.batch(function()
							held:set { id = "", h = 0 }
							gliding:set(false)
							if math.abs(offset:peek() - target) < 2 then
								offset:set(if old then math.max(0, live_target - excess) else PAST_END)
							end
						end)
						local function verify_landing()
							if shown_turn ~= view or glides ~= turn or wheeled_at >= landed_at then
								return
							end
							local cur_id = anchor_id_for(prompt_id)
							local cur_el = tops[cur_id] and tops[cur_id]:peek()
							local list_now = list:peek()
							if not cur_el or not list_now or cur_el.y == nil or list_now.y == nil then
								return
							end
							local delta = (cur_el.y :: number) - (list_now.y :: number)
							if at_end:peek() and delta < 0 then
								return
							end
							if math.abs(delta) >= 0.5 then
								offset:set(math.max(0, offset:peek() + delta))
							end
						end
						ui.after(0, verify_landing)
						ui.after(16, verify_landing)
						ui.after(48, verify_landing)
					end,
				})
			end
			ui.after(16, start_rise)
		end
		ui.after(16, function()
			if shown_turn ~= view or glides ~= turn then
				return
			end
			ui.batch(function()
				push()
				if not landing then
					local cur = offset:peek()
					offset:set(if cur >= 0.02 then cur - 0.01 else 0.01)
				end
			end)
			if landing then
				local waited = 0
				local function look()
					if shown_turn ~= view or glides ~= turn then
						return
					end
					local at = messages:index_of("id", landing)
					if at then
						rise(messages:at(at))
					elseif waited >= LANDING_MS then
						let_go()
					else
						waited += 16
						ui.after(16, look)
					end
				end
				look()
				return
			end
			local prompt: Message? = nil
			for i = count:peek(), 1, -1 do
				local m = messages:at(i)
				if m and m.role == "user" then
					prompt = m
					break
				end
			end
			rise(prompt)
		end)
	end
	local away = ui.state(`transcript_away{kept}`, false)
	local jump_w: number? = nil
	ui.effect(function()
		local shown = away:get()
		if props.on_jump_width then
			props.on_jump_width(if shown then jump_w else nil)
		end
	end)
	if props.on_jump_width then
		local say = props.on_jump_width
		ui.on_cleanup(function()
			say(nil)
		end)
	end
	if find then
		local f = find :: TranscriptFind
		ui.effect(function()
			local c = f.current()
			if not c then
				return
			end
			local m = messages:at(c.row)
			local row = if m then rows[m.id] else nil
			if row and row.outer:peek() then
				return
			end
			ui.after(0, function()
				local el = list:peek()
				if el then
					el:scroll_to_row(c.row, { align = "center" })
				end
			end)
		end)
	end
	local returning: { id: string, dy: number }? = nil
	local function hold_on(at: { id: string, dy: number }): boolean
		local r = rows[at.id]
		local row_el = r and r.outer:peek()
		local list_el = list:peek()
		if not row_el or not list_el or row_el.y == nil or list_el.y == nil then
			return false
		end
		local off = ((row_el.y :: number) - (list_el.y :: number)) - at.dy
		if math.abs(off) >= 0.5 then
			offset:set(math.max(0, offset:peek() + off))
		end
		return true
	end
	local function put_back(id: string): boolean
		local back = returning
		if not back or back.id ~= id then
			return false
		end
		return hold_on(back)
	end
	local function go_back(at: Anchor): boolean
		local index = messages:index_of("id", at.id)
		local el = list:peek()
		if not index or not el then
			return false
		end
		if not el.height or el.height <= 0 then
			waiting = { id = at.id, dy = at.dy }
			return true
		end
		here = { id = at.id, dy = at.dy, index = index }
		el:scroll_to_row(index, { align = "start" })
		local back = { id = at.id, dy = at.dy }
		returning = back
		local function correct()
			if returning ~= back then
				return
			end
			put_back(at.id)
		end
		ui.after(16, correct)
		ui.after(48, correct)
		ui.after(80, function()
			if returning == back then
				placing:set(false)
				returning = nil
			end
		end)
		return true
	end
	ui.effect(function()
		local target: any = waiting or here
		if not target then
			count:get()
			return
		end
		local index = messages:index_of("id", target.id)
		if not index then
			return
		end
		if waiting then
			local w = waiting :: Anchor
			waiting = nil
			go_back(w)
		elseif index ~= target.index and not at_end:peek() and not gliding:peek() then
			local at = { id = target.id, dy = target.dy }
			here = { id = target.id, dy = target.dy, index = index }
			ui.after(0, function()
				if here == nil or here.id ~= at.id or at_end:peek() or gliding:peek() then
					return
				end
				if not hold_on(at) then
					go_back(at)
				end
			end)
		end
	end)
	local hover = ui.state(`transcript_hover{kept}`, "")
	local function set_hover(id: string)
		if hover:peek() ~= id then
			trace("hover", id)
			hover:set(id)
		end
	end
	local keep = props.keep
	local function measure(): number
		local given: any = props.measure
		if type(given) == "function" then
			local follow: () -> number = given
			return follow()
		elseif type(given) == "number" then
			return given
		end
		return ui.theme.get("zeron.prose.measure") :: number
	end
	local function remember()
		if waiting then
			return
		end
		local el = list:peek()
		if not el or not el.y or not el.height or el.height <= 0 then
			return
		end
		local best: any = nil
		if not at_end:peek() then
			for id, r in rows do
				local row = r.outer:peek()
				if row and row.y and row.height and row.y + row.height > el.y and (not best or row.y < best.y) then
					best = { id = id, y = row.y, index = r.index:peek() }
				end
			end
		end
		here = if best then { id = best.id, dy = best.y - el.y, index = best.index } else nil
		if keep then
			keep:set(if best then { id = best.id, dy = best.y - el.y } else nil)
		end
	end
	local reading: { row: string, block: Ref, within: number, view: number? }? = nil
	local last_w: number? = nil
	local last_h: number? = nil
	local end_held = at_end:peek()
	ui.effect(function()
		if at_end:get() and not placing:get() then
			end_held = true
		end
	end)
	local function wheeled(): boolean?
		wheeled_at = ui.now()
		waiting = nil
		if gliding:peek() then
			glides += 1
			freeze_at = nil
			freeze_budget = 0
			if glide then
				glide:pause()
				glide = nil
			end
			gliding:set(false)
		end
		return nil
	end
	local focused_at = -math.huge
	local resizing_until = 0
	local resized_at = -math.huge
	local function find_reading()
		reading = nil
		local el = list:peek()
		if not el or not el.y or not el.height or el.height <= 0 then
			return
		end
		local top = el.y :: number
		local shown: { { id: string, el: any } } = {}
		for id, r in rows do
			local row = r.outer:peek()
			if row and row.y and row.height and row.y + row.height > top and row.y < top + el.height then
				table.insert(shown, { id = id, el = row })
			end
		end
		table.sort(shown, function(a, b)
			return a.el.y < b.el.y
		end)
		local crossing: { row: string, block: Ref, at: number, row_y: number }? = nil
		for _, r in shown do
			local set = BLOCKS[r.id]
			if not set then
				if r.el.y >= top then
					reading = { row = r.id, block = rows[r.id].outer, within = 0, view = r.el.y - top }
					return
				end
			else
				local pick: Ref? = nil
				local at: number? = nil
				for b in set do
					local be = b:peek()
					if be and be.y and be.height and be.y + be.height > top then
						if be.y >= top and (not at or be.y < at) then
							pick, at = b, be.y
						elseif be.y < top and not crossing then
							crossing = { row = r.id, block = b, at = be.y, row_y = r.el.y }
						end
					end
				end
				if pick and at then
					reading = { row = r.id, block = pick, within = at - r.el.y, view = at - top }
					return
				end
			end
		end
		if crossing then
			reading = { row = crossing.row, block = crossing.block, within = crossing.at - crossing.row_y, view = crossing.at - top }
		end
	end
	local function keep_reading()
		local r = reading
		if not r or at_end:peek() then
			return
		end
		local row = rows[r.row]
		local row_el = row and row.outer:peek()
		local be = r.block:peek()
		if not row_el or not be or row_el.y == nil or be.y == nil then
			return
		end
		local within = (be.y :: number) - (row_el.y :: number)
		local d = within - r.within
		if math.abs(d) >= 0.5 then
			offset:set(math.max(0, offset:peek() + d))
		end
		r.within = within
	end
	local function rested()
		remember()
		find_reading()
		if not at_end:peek() and not gliding:peek() and (ui.now() >= resizing_until or wheeled_at >= resized_at) then
			end_held = false
		end
		local h = held:peek()
		if h.id ~= "" and not gliding:peek() then
			local r = rows[h.id]
			local row_el = r and r.outer:peek()
			local el = list:peek()
			local away_from_view = not row_el
				or not el
				or row_el.y == nil
				or row_el.height == nil
				or el.y == nil
				or el.height == nil
				or (row_el.y :: number) + (row_el.height :: number) <= (el.y :: number)
				or (row_el.y :: number) >= (el.y :: number) + (el.height :: number)
			if away_from_view then
				held:set { id = "", h = 0 }
			end
		end
	end
	local rest = ui.debounced(offset, 150, { every = true })
	ui.after(150, rested)
	local first = true
	ui.effect(function()
		rest:get()
		if first then
			first = false
			return
		end
		rested()
	end)
	local spot = ui.use_state(nil :: any)
	local editor = ui.use_state(nil :: any)
	local function quote_key(): string?
		return if props.session then props.session:get() else props.quote_key
	end
	local function row_at(y: number): any
		for _, r in rows do
			local el = r.outer:peek()
			if el and el.y and el.height and y >= el.y and y < el.y + el.height then
				return r
			end
		end
		return nil
	end
	local comment_serial = 0
	local flash_quote = ui.use_state(nil :: string?)
	local flash_cancel: (() -> ())? = nil
	local inline = InlineQuotes.new(quote_key, function(q: any, id: any, ref: Ref)
		local el, view = ref:peek(), list:peek()
		if not el or not view then return end
		spot:set(nil)
		comment_serial += 1
		editor:set({ token = comment_serial, q = q, id = id, y = math.max(MARGIN, (el.y or 0) - (view.y or 0) + 24 + CLEAR), left = (el.x or 0) - (view.x or 0), offset = offset:peek() })
	end, function(y: number): string?
		local row = row_at(y)
		return if row then row.m.id else nil
	end, function(id: string?): boolean
		if id == nil then return true end
		local ed = editor:get()
		if ed and ed.id == id then return true end
		if ComposerCargo.hovered:get() == id then return true end
		return flash_quote:get() == id
	end)
	local last_open_seq = 0
	ui.effect(function()
		local req = ComposerCargo.open_quote_request:get()
		if not req or req.seq == last_open_seq then return end
		local k = quote_key()
		if not k then return end
		local found: any = nil
		for _, item in Shared.peek_cargo(k) do
			if item.id == req.id and item.kind == "annotation" and item.quote then
				found = item
				break
			end
		end
		if not found then return end
		last_open_seq = req.seq
		local target_msg = found.msg_id or (found.segments and found.segments[1] and found.segments[1].msg_id)
		local el = list:peek()
		if el and target_msg then
			local row_index = messages:index_of("id", target_msg)
			if row_index then
				el:scroll_to_row(row_index, { align = "center" })
			end
		end
		if flash_cancel then
			flash_cancel()
			flash_cancel = nil
		end
		flash_quote:set(found.id)
		flash_cancel = ui.after(1800, function()
			flash_cancel = nil
			if flash_quote:peek() == found.id then
				flash_quote:set(nil)
			end
		end)
	end)
	local function cancel_comment()
		comment_serial += 1
		editor:set(nil)
		inline.pending:set(nil)
		inline.select({})
	end
	local read = SelectionMenu.read
	local function who_of(first: Message?, final: Message?): string
		local function name(m: Message): string
			return if m.role == "user" then locale.s("ds.transcript.you") else m.model or locale.s("ds.transcript.agent")
		end
		if not first or not final then return locale.s("ds.transcript.several_messages") end
		if first.id == final.id then return name(first) end
		local a, b = messages:index_of("id", first.id), messages:index_of("id", final.id)
		if not a or not b then return locale.s("ds.transcript.several_messages") end
		local span = math.abs(b - a) + 1
		if span == 2 and name(first) ~= name(final) then
			return locale.s("ds.transcript.two_names", { first = name(first), final = name(final) })
		end
		return locale.s("ds.transcript.n_messages", { n = tostring(span) })
	end
	local function message_of(id: string): Message?
		local at = messages:index_of("id", id)
		return if at then messages:at(at) else nil
	end
	local function place(s: any): any
		local el = list:peek()
		if not el or not el.x or not el.y or not el.width or not el.height then
			return nil
		end
		local b, t = s.bottom or s.top, s.top or s.bottom
		if not b or not t then
			return nil
		end
		local floor = el.height - foot() - ACTION - (if away:peek() then FOOT else MARGIN)
		local below = b.y + b.h + CLEAR - el.y
		if below <= floor then
			return { y = below, right = b.x + b.w - el.x }
		end
		local above = t.y - CLEAR - ACTION - el.y
		if above >= MARGIN then
			return { y = above, left = t.x - el.x }
		end
		return { y = floor, right = b.x + b.w - el.x }
	end
	local function selection_ids(s: any): { string }
		if s.message_ids then return s.message_ids end
		local ids, seen = {}, {}
		local function add(y: number)
			local row = row_at(y)
			if row and not seen[row.m.id] then
				seen[row.m.id] = true
				table.insert(ids, row.m.id)
			end
		end
		for _, source in s.segments or {} do
			local r = source.bounds or (source.rects and source.rects[1])
			if r then add(r.y + (r.h or r.height or 0) / 2) end
		end
		if #ids == 0 then
			if s.top then add(s.top.y + s.top.h / 2) end
			if s.bottom then add(s.bottom.y + s.bottom.h / 2) end
		end
		if #ids > 1 then
			local a, b = messages:index_of("id", ids[1]), messages:index_of("id", ids[#ids])
			if a and b then
				ids = {}
				for i = math.min(a, b), math.max(a, b) do table.insert(ids, messages:at(i).id) end
			end
		end
		return ids
	end
	local function quote_of(s: any): Quote.Quote
		local ids = selection_ids(s)
		local first = if ids[1] then message_of(ids[1]) else nil
		local final = if ids[#ids] then message_of(ids[#ids]) else nil
		local from = if first and #ids == 1 then first.at else nil
		local q: any = inline.capture({ text = s.text, who = who_of(first, final), from = from, msg_id = if first then first.id else nil }, s)
		local segments = q.segments
		if segments and #segments > 0 then
			-- A partial map supplements missing endpoints, never replaces known ones.
			first = first or message_of(segments[1].msg_id)
			final = final or message_of(segments[#segments].msg_id)
		end
		q.msg_id = if first then first.id else nil
		q.who = who_of(first, final)
		q.from = if first and final and first.id == final.id then first.at else nil
		return q
	end
	local function settle()
		local s = read()
		if not s then spot:set(nil); return end
		local at = place(s)
		if at then
			local q = quote_of(s)
			if not string.find(q.text, "%S") then at = nil
			else at.q, at.selection, at.offset = q, s, offset:peek() end
		end
		spot:set(at)
	end
	local function take(act: ((q: Quote.Quote) -> ())?, q: Quote.Quote?)
		spot:set(nil)
		SelectionMenu.clear()
		if q and act then
			act(q)
		end
	end
	local function comment(q: any, s: any)
		-- Preserve source ownership before maps add headroom or reflow a row.
		s = table.clone(s)
		s.message_ids = selection_ids(s)
		if s.segments then
			s.segments = table.clone(s.segments)
			for i, source in s.segments do
				local copy = table.clone(source)
				local r = source.bounds or (source.rects and source.rects[1])
				local row = if r then row_at(r.y + (r.h or r.height or 0) / 2) else nil
				copy.msg_id = if row then row.m.id else source.msg_id
				s.segments[i] = copy
			end
		end
		local ids = selection_ids(s)
		inline.select(ids)
		comment_serial += 1
		local token, key = comment_serial, quote_key()
		inline.ready(ids, function(): boolean
			if token ~= comment_serial or key ~= quote_key() then return false end
			for _, id in ids do if not message_of(id) then return false end end
			return true
		end, function()
		q = quote_of(s)
		local el = list:peek()
		if not el or not s.top then return end
		q = table.clone(q)
		local saved, id = inline.existing(q)
		q.index = if saved then saved.index else inline.next_index()
		if saved then q.note = saved.note end
		spot:set(nil)
		inline.pending:set(if id then nil else q)
		comment_serial += 1
		editor:set({ token = comment_serial, q = q, id = id, y = math.max(MARGIN, (s.bottom or s.top).y + ((s.bottom or s.top).h or 20) + CLEAR - (el.y or 0)), left = s.top.x - (el.x or 0), offset = offset:peek() })
		SelectionMenu.clear()
		end)
	end
	local function offers(s: any): { any }
		spot:set(nil)
		local q = quote_of(s)
		if not string.find(q.text, "%S") then return {} end
		local out: { any } = {}
		if props.on_attach then
			table.insert(out, {
				label = locale.s("ds.transcript.add_to_chat"),
				icon = "chat-round-line",
				on_select = function() comment(q, s) end,
			})
		end
		local side = props.on_side_chat or props.on_mention
		if side and (props.can_ask_side == nil or props.can_ask_side()) then
			table.insert(out, {
				label = locale.s("ds.transcript.ask_side"),
				icon = "chat-round-line",
				on_select = function() take(side, q) end,
			})
		end
		return out
	end
	ui.effect(function()
		local at = spot:get()
		if at and math.abs(offset:get() - at.offset) > 1 then
			spot:set(nil)
		end
	end)
	local editing_key = quote_key()
	ui.effect(function()
		local key = quote_key()
		if key ~= editing_key then
			editing_key = key
			cancel_comment()
		end
	end)
	local function same_selection(a: any, b: any): boolean
		if a.text ~= b.text or a.start_byte ~= b.start_byte or a.end_byte ~= b.end_byte then return false end
		local first, last = a.segments or {}, b.segments or {}
		if #first ~= #last then return false end
		for i, segment in first do
			local other = last[i]
			-- Not the node: a paragraph being written is drawn anew as it grows.
			if segment.start_byte ~= other.start_byte or segment.end_byte ~= other.end_byte then return false end
		end
		return true
	end
	local Action = ui.component(function(): Node
		local pill = ui.ref()
		-- As a paragraph is drawn anew its selection reads empty for a frame: look again before closing.
		local function look(at: any, tries: number)
			ui.after(16, function()
				if spot:peek() ~= at or read() then return end
				if tries > 1 then look(at, tries - 1) else spot:set(nil) end
			end)
		end
		ui.every(WATCH, function()
			local at, s = spot:peek(), read()
			if not s then
				look(at, 4)
			elseif at and not same_selection(s, at.selection) then
				spot:set(nil)
				return false
			end
			return true
		end)
		local function word(text: Label, label: Label, act: ((q: Quote.Quote) -> ())?): Node
			return Button {
				tone = "ghost", size = "sm", shape = "pill",
				label = label,
				on_click = function()
					local at = spot:peek()
					take(act, if at then at.q else nil)
				end,
				text,
			}
		end
		local stood: any = nil
		local function standing(): any
			stood = spot:get() or stood
			return stood
		end
		local bar: ContainerProps = {
			ref = pill,
			absolute = true,
			top = function(): number
				local at = standing()
				return if at then at.y else 0
			end,
			left = function(): number
				local at = standing()
				local el = list:peek()
				if not at or not el then
					return 0
				end
				local w = pill.width or 0
				local x = if at.left then at.left else at.right - w
				return math.clamp(x, MARGIN, math.max(MARGIN, (list.width or 0) - w - MARGIN))
			end,
			gap = "$zeron.space.hair",
			items = "center",
			shadow = "$shadow.md",
			selectable = false,
			if props.on_attach then word(locale.t("ds.transcript.add_to_chat"), locale.t("ds.transcript.add_to_chat"), function(q)
				-- take clears the native selection before invoking us, so retain its payload on q.
				comment(q, q.selection)
			end) else nil,
			if props.on_attach and (props.on_side_chat or props.on_mention) and (props.can_ask_side == nil or props.can_ask_side()) then ui.div {
				w = 1, h = 14, bg = "$border.subtle",
			} else nil,
			if (props.on_side_chat or props.on_mention) and (props.can_ask_side == nil or props.can_ask_side()) then word(locale.t("ds.transcript.ask_side"), locale.t("ds.transcript.ask_side"), props.on_side_chat or props.on_mention) else nil,
		}
		control.contain(glass.style(bar, "menu"), { radius = "$radius.full", inset = "$zeron.space.hair", border = 1 })
		return ui.row(bar)
	end)
	local CommentEditor = ui.component(function(): Node
		local at = editor:peek()
		local editing = at.id ~= nil
		local draft = ui.use_state(at.q.note or "")
		local pill = ui.ref()
		local submitter = { dictating = ui.use_state(false) } :: any
		local function submit()
			local q = table.clone(at.q)
			q.note = draft:peek()
			if at.id then
				inline.save(at.id, q.note)
			elseif props.on_attach then
				props.on_attach(q)
			end
			cancel_comment()
		end
		local function remove_comment()
			if at.id then
				inline.remove(at.id)
			end
			cancel_comment()
		end
		local function anchor(): (any?, any?, any?)
			-- These are geometry dependencies, not editor identity: scrolling,
			-- reflow and virtual remounts must never recreate the draft.
			offset:get()
			sized:get()
			local ref, segment = inline.anchor(at.q)
			return if ref then ref:get() else nil, segment, list:get()
		end
		local COMMENT_W = 300
		local card: any = {
			ref = pill,
			absolute = true,
			top = function(): number
				local el, segment, view = anchor()
				local h = pill.height or 76
				local y = at.y
				local floor = math.max(MARGIN, (list.height or 0) - foot() - h - MARGIN)
				if el and view and el.y and view.y then
					local line_top = el.y - view.y + math.min(segment.line_y or 0, math.max(0, (el.height or 0) - 24))
					local below = line_top + 24 + CLEAR
					local above = line_top - h - CLEAR
					y = if below <= floor or above < MARGIN then below else above
				end
				-- If its passage unmounts, keep the editor/draft clamped in view.
				return math.clamp(y, MARGIN, floor)
			end,
			left = function(): number
				local el, segment, view = anchor()
				local x = if el and view and el.x and view.x then el.x - view.x + (segment.line_x or 0) else at.left
				return math.clamp(x, MARGIN, math.max(MARGIN, (list.width or 0) - (pill.width or COMMENT_W) - MARGIN))
			end,
			w = function(): number return math.min(COMMENT_W, math.max(0, (list.width or (COMMENT_W + MARGIN * 2)) - MARGIN * 2)) end,
			px = "$space.3",
			pt = "$space.3",
			pb = "$space.3",
			gap = "$space.2",
			selectable = false,
			require("@self/text_area") {
				value = draft, label = locale.t("workspace.annotation.optional"),
				placeholder = locale.t("workspace.annotation.placeholder"),
				rows = 1, max_rows = 6, autofocus = true, w_full = true,
				submitter = submitter, on_submit = submit,
				on_key = function(e: any): boolean
					if e.key == "Escape" then cancel_comment(); return true end
					if e.key == "Enter" and not e.shift then
						if submitter.send then submitter.send() else submit() end
						return true
					end
					return false
				end,
			},
			ui.row {
				w_full = true,
				gap = "$space.1",
				items = "center",
				if editing then Button {
					tone = "ghost",
					shape = "pill",
					size = "sm",
					icon = true,
					shrink = 0,
					label = locale.t("workspace.annotation.delete"),
					on_click = remove_comment,
					Icon { name = "trash-bin-minimalistic", size = 15 },
				} else nil,
				ui.div { grow = 1 },
				if editing then Button {
					tone = "secondary",
					shape = "pill",
					size = "sm",
					shrink = 0,
					label = locale.t("common.cancel"),
					on_click = cancel_comment,
					locale.t("common.cancel"),
				} else nil,
				if editing then Button {
					tone = "primary",
					shape = "pill",
					size = "sm",
					shrink = 0,
					label = locale.t("common.save"),
					on_press = function() if submitter.press then submitter.press() end end,
					on_click = function() if submitter.send then submitter.send() else submit() end end,
					locale.t("common.save"),
				} else Button {
					tone = "primary",
					shape = "pill",
					size = "sm",
					icon = true,
					shrink = 0,
					label = locale.s("ds.transcript.add_to_chat"),
					on_press = function() if submitter.press then submitter.press() end end,
					on_click = function() if submitter.send then submitter.send() else submit() end end,
					Icon { name = "arrow-up", size = 14 },
				},
			},
		}
		glass.style(card, "menu")
		return ui.overlay {
			absolute = true, left = 0, right = 0, top = 0, bottom = 0,
			ui.div { absolute = true, left = 0, right = 0, top = 0, bottom = 0, on_click = cancel_comment },
			ui.column(card),
		}
	end)
	local pending: (() -> ())? = nil
	ui.effect(function()
		local here = (at_end:get() and not placing:get()) or gliding:get()
		if pending then
			pending()
			pending = nil
		end
		if here then
			away:set(false)
		else
			pending = ui.after(150, function()
				pending = nil
				away:set(true)
			end)
		end
	end)

	local function row(m: Message, index: State<number>, state: State<Message>): Node
		local mine = m.role == "user"
		local function need(): number
			local h = held:get()
			if h.id == m.id then
				return h.h
			end
			local i = index:get()
			if i ~= count:get() then
				return 0
			end
			if mine then
				if not sent_here(m.id) then
					return 0
				end
				return math.max(0, (list.height or 0) - switch_height_above(i))
			end
			if i < 2 then
				return 0
			end
			local p = pin:get()
			local prompt = messages:at(i - 1)
			if not prompt or prompt.id ~= p.id or not sent_here(prompt.id) then
				return 0
			end
			local sw_h = switch_height_above(i - 1)
			local prompt_pt = if switch_above_index(i - 1) then SEAM_GAP else TURN_GAP
			return math.max(0, (list.height or 0) - (p.h + prompt_pt) - sw_h)
		end
		local function last(): boolean
			return index:get() == count:get()
		end
		local inner = ui.ref()
		local outer = ui.ref()
		local row_w: number? = nil
		rows[m.id] = { outer = outer, inner = inner, index = index, m = m, state = state }
		ui.on_cleanup(function()
			rows[m.id] = nil
		end)
		local function pt(): number
			if m.role == "wake" then
				return 0
			end
			if mine and index:get() > 1 then
				local prev = messages:at(index:get() - 1)
				if prev and is_seam(prev) then
					return SEAM_GAP
				end
			end
			return TURN_GAP
		end
		local function hovered(): boolean
			return hover:get() == m.id
		end
		if mine or is_seam(m) then
			tops[m.id] = outer
			ui.on_cleanup(function()
				tops[m.id] = nil
			end)
		end
		runways[m.id] = {
			need = need,
			own = function(): number
				return (inner.height or 0) + pt()
			end,
			outer_h = function(): number
				return outer.height or sizes[m.id] or 0
			end,
		}
		ui.on_cleanup(function()
			runways[m.id] = nil
		end)
		local own = if m.role == "user" or is_seam(m) or m.role == "wake" then nil else reply_links(props, m.id)
		return ui.row {
			ref = outer,
			on_wheel = wheeled,
			on_resize = function(size: { w: number, h: number })
				if TRACING then
					trace("row", m.id, size.h, need())
				end
				size_row(m.id, size.h)
				put_back(m.id)
				local width_changed = row_w ~= nil and math.abs(size.w - (row_w :: number)) >= 0.5
				row_w = size.w
				if not end_held and reading and reading.row == m.id and (width_changed or ui.now() < resizing_until) then
					keep_reading()
				end
			end,
			w_full = true,
			justify = "center",
			items = "start",
			px = if props.side then ui.raw(props.side, "a little wider than the composer") else "$space.5",
			pt = function(): number
				return ui.raw(pt(), "Zeron's gaps over a message (transcript.rs top_gap_for)")
			end,
			pb = function(): number
				return if last() then ui.raw(TAIL + foot_target(), "the air at its end, and the room held for what floats over its foot") else 0
			end,
			relative = true,
			min_h = need,
			ui.presence(function(): boolean return inline.active(m.id) end, function(annotated: boolean): Node
			return ui.column {
				ref = inner,
				provide = { inline_quotes = if annotated then inline else nil, message = m.id },
				on_resize = if mine
					then function(size: { w: number, h: number })
						if index:peek() >= count:peek() - 1 then
							local prev = pin:peek()
							if prev.id ~= m.id or math.abs(prev.h - size.h) >= 0.5 then
								pin:set { id = m.id, h = size.h }
							end
						end
					end
					else nil,
				w_full = true,
				max_w = measure,
				min_w = 0,
				on_hover = if is_seam(m)
					then nil
					else function(inside: boolean)
						if inside then
							set_hover(m.id)
						elseif hover:peek() == m.id then
							set_hover("")
						end
					end,
				if is_seam(m) then seam(m)
					elseif m.role == "wake" then ui.column {
						w_full = true,
						provide = { message = m.id },
						waiting_line(state, nil, props.turn_state),
					}
					elseif mine then ui.column {
						hook = "chat.message.prompt",
						class = "message message-user",
						provide = { message = m.id },
						w_full = true,
						if m.sender then sender_line(m, props) else nil,
						MessageRail.Probe { edge = "before", message = m.id, name = props.name },
						UserMessage {
							id = m.id,
							text = m.text,
							attachments = m.attachments,
							now = function(): any
								return state:get()
							end,
							open = props.open_link,
							owner = props.link_owner,
							web_panel = props.link_panel,
							link_menu = props.link_menu,
							link_chip = props.link_chip,
							pictures = props.sent_pictures,
							find = if find_for then find_for(`{m.id}:u`) else nil,
						},
						MessageRail.Probe { edge = "after", message = m.id, name = props.name },
						ui.show(function(): boolean
							return (state:get().omitted or 0) > 0
						end, ui.text {
							function(): string
								return locale.s("ds.transcript.context_omitted", { n = state:get().omitted or 0 })
							end,
							w_full = true, align = "right", wrap = true,
							text_size = "$font.size.sm", color = "$text.secondary",
						}),
						strip(m, state, hovered),
						waiting_line(state, props.on_retry, props.turn_state),
					}
					else reply(m, state, props.draft, hovered, props.compact, { on_branch = props.on_branch, branch_locked = props.branch_locked, branch_offered = props.branch_offered, on_add_to_chat = props.on_add_to_chat, can_add_to_chat = props.can_add_to_chat, turn_state = props.turn_state, view = list, offset = offset, at_end = at_end, row = outer, pictures = props.pictures, shown_pictures = props.sent_pictures, open = own.open, owner = own.owner_of, web_panel = own.web_owner, link_menu = own.link_menu, link_chip = own.link_chip, file_link = own.file_link, file_cards = own.file_cards, code = own.code, busy = own.busy, open_path = own.open_path, path_menu = own.path_menu, path_tip = own.path_tip, open_subagent = props.on_open_subagent, chat_of = props.chat_of, open_chat = props.open_sender, find = find_for }),
			} end, { w_full = true, max_w = measure, min_w = 0 }),
		}
	end

	local function List(): Node
		return ui.list {
			id = "transcript",
			ref = list,
			label = locale.t("ds.transcript.conversation"),
			data = messages,
			key = "id",
			row = row,
			row_text = function(i: number): string
				local m = messages:at(i)
				return if m then m.text else ""
			end,
			offset = offset,
			on_mount = function(_el)
				local at = if keep and not was_at_end then keep:peek() else nil
				if at and go_back(at) then
					return
				end
				if at then
					waiting = { id = at.id, dy = at.dy }
				end
				placing:set(false)
				to_end(list, offset, count:peek())
			end,
			measured = true,
			on_resize = function(size: { w: number, h: number })
				local held = waiting
				if held and size.h > 0 and messages:index_of("id", held.id) then
					waiting = nil
					go_back(held)
				end
				local widened = last_w ~= nil and math.abs(size.w - last_w) >= 0.5
				local changed = widened or (last_h ~= nil and math.abs(size.h - last_h) >= 0.5)
				last_w, last_h = size.w, size.h
				local r = reading
				if widened and r and not end_held and r.view ~= nil then
					local function settle()
						if end_held or reading ~= r then
							return
						end
						local be, list_el = r.block:peek(), list:peek()
						if not be or not list_el or be.y == nil or list_el.y == nil then
							return
						end
						local off = ((be.y :: number) - (list_el.y :: number)) - r.view
						if math.abs(off) >= 0.5 then
							offset:set(math.max(0, offset:peek() + off))
						end
					end
					ui.after(0, settle)
					ui.after(16, settle)
					ui.after(48, settle)
				end
				if changed then
					resized_at = ui.now()
					resizing_until = resized_at + 300
					if end_held and not gliding:peek() then
						local el = list:peek()
						if el then
							el:scroll_to_row(count:peek(), { align = "end" })
						end
						local armed = ui.now()
						ui.after(0, function()
							if not end_held or gliding:peek() then
								return
							end
							if wheeled_at >= armed and not at_end:peek() then
								trace("scrolled away mid-resize: the end let go", offset:peek())
								end_held = false
								return
							end
							if focused_at >= armed then
								trace("focus came in mid-resize: the end let go", offset:peek())
								end_held = false
								return
							end
							to_end(list, offset, count:peek())
						end)
						return
					end
				end
				if reading == nil then
					find_reading()
				end
			end,
			on_focus = function()
				focused_at = ui.now()
			end,
			follow = true,
			at_end = at_end,
			height = ESTIMATE,
			estimate = ROW_ESTIMATE,
			overscan = 3,
			w_full = true,
			h_full = true,
			fade = function(): { number }
				return { 24, math.max(24, foot_target()) + (props.fade_lead or 0) }
			end,
			scroll_padding = function(): { top: number, bottom: number }
				return { top = 24 + 8, bottom = math.max(24, foot_target()) + 8 }
			end,
			snap = true,
		}
	end
	local placed = ui.use_state(0)
	local function fresh(id: string?)
		if id == showing then
			return
		end
		showing = id
		shown_turn += 1
		opened_at = ui.now()
		if not props.ref then
			list = ui.ref()
		end
		was_at_end = was_at_end_of(id)
		restoring = props.keep ~= nil and props.keep:peek() ~= nil and not was_at_end
		if glide then
			glide:pause()
			glide = nil
		end
		here, waiting, returning, reading = nil, nil, nil, nil
		sizes, known, seen_n = {}, 0, 0
		last_w, last_h = nil, nil
		end_held = not restoring
		wheeled_at, focused_at, resizing_until, resized_at = -math.huge, -math.huge, 0, -math.huge
		freeze_at = nil
		freeze_budget = 0
		ui.batch(function()
			at_end:set(not restoring)
			placing:set(restoring)
			held:set { id = "", h = 0 }
			gliding:set(false)
			pin:set { id = "", h = 0 }
			hover:set("")
			spot:set(nil)
			cancel_comment()
			sized:set(sized:peek() + 1)
		end)
		ui.after(150, rested)
		placed:set(placed:peek() + 1)
	end

	return ui.overlay {
		w_full = true,
		h_full = true,
		Lightbox.Host(),
		on_hover = function(inside: boolean)
			if not inside then
				hover:set("")
			end
		end,
		ui.div {
			absolute = true,
			left = 0,
			right = 0,
			top = 0,
			bottom = 0,
			SelectionMenu {
				w_full = true,
				h_full = true,
				more = offers,
				on_release = if props.on_side_chat or props.on_mention or props.on_attach
					then function()
						ui.after(0, settle)
					end
					else nil,
				if props.session
					then ui.presence(function(): string
						return (props.session :: State<string?>):get() or ""
					end, function(id: string): Node
						fresh(if id == "" then nil else id)
						return List()
					end, { w_full = true, h_full = true })
					else List(),
			},
		},
		Rail {
			id = "transcript-rail",
			offset = offset,
			settle = function(): number
				return placed:get()
			end,
			extent = extent,
			view = function(): number
				return list.height or 0
			end,
			track = function(): number
				return list.height or 0
			end,
		},
		ui.presence(function()
			return if spot:get() then "shown" else nil
		end, function()
			return Action {}
		end, {
			absolute = true,
			left = 0,
			right = 0,
			top = 0,
			bottom = 0,
			pointer_events = "none",
			enter = { opacity = { 0, 1 }, y = { 4, 0 }, duration = 140, ease = "outQuad" },
			exit = { opacity = 0, duration = 90 },
		}),
		ui.presence(function()
			local at = editor:get()
			return if at then tostring(at.token) else nil
		end, function() return CommentEditor {} end, { pointer_events = "none", absolute = true, left = 0, right = 0, top = 0, bottom = 0 }),
		ui.row {
			absolute = true,
			left = 0,
			right = 0,
			bottom = function(): number
				local f = foot()
				return if f > 0 then f + 2 else 0
			end,
			pt = ui.raw(36, "room above the floating pill for its drop shadow when clipped above the composer"),
			pb = function(): number
				return ui.raw(if foot() > 0 then 4 else 6, "Zeron's: the pill floats six above the composer")
			end,
			overflow = "hidden",
			justify = "center",
			pointer_events = "none",
			x = motion.spring(ui.computed(function(): number
				local other = if props.beside then props.beside() else nil
				return if other and other > 0 then -(other + 8) / 2 else 0
			end), { stiffness = 380, damping = 30 }),
			ui.presence(function()
				return if away:get() then "away" else nil
			end, function()
				local pill = glass.style({
					label = locale.t("ds.transcript.jump_to_latest"),
					h = 30,
					px = "$space.3",
					gap = "$space.2",
					items = "center",
					rounded = "$zeron.prose.bubble.radius",
					cursor = "pointer",
					color = "$text.primary",
					text_size = "$font.size.sm",
					weight = "$font.weight.medium",
					hover = { bg = "$zeron.menu.solid" },
					active = { bg = "$zeron.menu.solid" },
				}, "menu")
				pill.shadow = "$shadow.md"
				local pill_ref = ui.ref()
				pill.ref = pill_ref
				pill.on_resize = function(size: { w: number, h: number })
					jump_w = size.w
					if props.on_jump_width and away:peek() then
						props.on_jump_width(size.w)
					end
				end
				pill.on_click = function()
					if props.on_jump then
						local el = pill_ref:peek()
						if el then
							el:blur()
						end
						props.on_jump()
					end
					show_end()
				end
				pill[1] = ui.show(writing, status.StatusDot { kind = "working" })
				pill[2] = ui.text(function()
					return if writing:get() then locale.s("ds.transcript.new_reply") else locale.s("ds.transcript.jump_to_latest")
				end)
				pill[3] = Icon { name = "arrow-down", size = 14 }
				return ui.button(pill)
			end, {
				enter = { opacity = { 0, 1 }, y = { 8, 0 }, duration = 180, ease = "outQuad" },
				exit = { opacity = 0, y = 8, duration = 120 },
			}),
		},
	}
end

local KNOWN_HARNESSES: { [string]: { label: string, mark: Mark.Name } } = {
	["claude-code"] = { label = "Claude Code", mark = "claude" },
	["codex"] = { label = "Codex", mark = "openai" },
	["cursor"] = { label = "Cursor", mark = "cursor" },
	["grok"] = { label = "Grok", mark = "grok" },
	["devin"] = { label = "Devin", mark = "devin" },
	["opencode"] = { label = "OpenCode", mark = "opencode" },
	["pi"] = { label = "Pi", mark = "pi" },
	["omp"] = { label = "Oh My Pi", mark = "omp" },
	["hermes"] = { label = "Hermes", mark = "hermes" },
	["antigravity"] = { label = "Antigravity", mark = "antigravity" },
	["muse"] = { label = "Muse", mark = "muse" },
	["mock"] = { label = "Mock", mark = "claude" },
}

local function harness_side(catalog: any, id: string): (string, Mark.Name?)
	if catalog and catalog.harnesses then
		for _, h in catalog.harnesses do
			if h.id == id then
				return h.label or id, h.mark
			end
		end
	end
	local known = KNOWN_HARNESSES[id]
	if known then
		return known.label, known.mark
	end
	if string.sub(id, 1, 4) == "acp." then
		return id, id :: any
	end
	return id, nil
end

local function session_harness(catalog: any, sess: any): string?
	if not sess then
		return nil
	end
	if type(sess.agent) == "string" and sess.agent ~= "" then
		return sess.agent
	end
	if type(sess.harness) == "string" and sess.harness ~= "" then
		return sess.harness
	end
	if type(sess.model) == "string" and sess.model ~= "" then
		if catalog and catalog.models then
			for _, m in catalog.models do
				if m.value == sess.model and type(m.harness) == "string" and m.harness ~= "" then
					return m.harness
				end
			end
		end
		return string.match(sess.model, "^([^/]+)/")
	end
	return nil
end

local function switch_row(catalog: any, from_harness: string?, to_harness: string?, mid: string): Message?
	if not from_harness or not to_harness or from_harness == "" or to_harness == "" or from_harness == to_harness then
		return nil
	end
	local from_label, from_mark = harness_side(catalog, from_harness)
	local to_label, to_mark = harness_side(catalog, to_harness)
	return {
		id = `switch:{mid}`,
		role = "switch",
		text = "",
		from = from_label,
		to = to_label,
		from_mark = from_mark,
		to_mark = to_mark,
	}
end

return {
	Transcript = Transcript,
	PAST_END = PAST_END,
	sent_here = mark_sent,
	session_harness = session_harness,
	switch_row = switch_row,
	latest = function(name: string?)
		local go = if name then named_shown[name] else shown
		if go then
			go()
		end
	end,
	send = function(push: () -> (), id: string?, name: string?)
		if id then
			mark_sent(id)
		end
		local go = if name then named_sending[name] else sending
		if go then
			go(push)
		else
			push()
		end
	end,
	steer = function(deliver: () -> (), id: string, name: string?)
		mark_sent(id)
		local go = if name then named_sending[name] else sending
		if go then
			go(deliver, id)
		else
			deliver()
		end
	end,
}
