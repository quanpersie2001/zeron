local locale = require("@self/locale")
local glass = require("@self/glass")
local look = require("@self/look")
local motion = require("@self/motion")

local MIN_WIDTH = 768
-- gpui gates on the conversation column less 10 (shell.rs `main_width`).
local GUTTER = 10
local SOURCE_BYTES = 2048
local ROW_BYTES = 400
local SPACING, SLOT = 8, 10
local HEIGHT_SHARE, MAX_HEIGHT = 0.7, 640
local EDGE_FADE = 24
local HIT_WIDTH = 32
local LEFT = 16
-- gpui's band starts at OWN_SEND_TOP_INSET_PX, 10 under a title bar that zgx's list starts below.
local BAND_TOP = 10
local CARD_MARGIN = 8
local PANEL_W, PANEL_PAD = 300, 6
local HEAD_H, ROW_H = 24, 44
local MAX_PANEL_H = 400
local CLOSE_MS = 120

local M = {}
local probe_rows: { [string]: { [string]: { before: any?, after: any? } } } = {}
local function probe_tick(owner: string): State<number>
	return ui.state(`message_rail.probes{owner}`, 0)
end

M.Probe = ui.component(function(props: { edge: string, message: string, name: string? }): Node
	local owner, message = props.name or "", props.message
	local rows = probe_rows[owner] or {}
	probe_rows[owner] = rows
	local tick = probe_tick(owner)
	local mine = {}
	ui.on_cleanup(function()
		local row = rows[message]
		local held = if row then row[props.edge] else nil
		if held and held.token == mine then row[props.edge] = nil end
		if row and row.before == nil and row.after == nil then rows[message] = nil end
		if next(rows) == nil then probe_rows[owner] = nil end
		tick:add(1)
	end)
	return ui.div {
		w = 0, h = 0, pointer_events = "none", aria_hidden = true,
		on_mount = function(el: any)
			probe_rows[owner] = rows
			local row = rows[message] or {}
			rows[message] = row
			row[props.edge] = { token = mine, el = el }
			tick:add(1)
		end,
	}
end)

function M.visible(width: number): boolean
	return width - GUTTER >= MIN_WIDTH
end

function M.height(n: number): number
	return math.max(0, n - 1) * SPACING
end

function M.window(content: number, band: number): number
	return math.min(content, math.max(math.min(band * HEIGHT_SHARE, MAX_HEIGHT), SLOT * 4))
end

function M.follow(scroll: number, window: number, content: number, top: number, bottom: number, margin: number): number
	margin = math.min(margin, math.max(0, (window - (bottom - top)) / 2))
	if bottom + margin > scroll + window then
		scroll = bottom + margin - window
	end
	if top - margin < scroll then
		scroll = top - margin
	end
	return math.clamp(scroll, 0, math.max(0, content - window))
end

function M.offset(ix: number, n: number, height: number): number
	return if n <= 1 then 0 else (math.min(ix, n) - 1) / (n - 1) * height
end

function M.at(n: number, height: number, y: number): number?
	if n == 0 then
		return nil
	end
	if n == 1 or height <= 0 then
		return 1
	end
	local progress = math.clamp(y / height, 0, 1)
	return math.min(math.floor(progress * (n - 1) + 0.5), n - 1) + 1
end

function M.width(distance: number?): number
	if distance == 0 then
		return 24
	elseif distance == 1 then
		return 16
	elseif distance == 2 then
		return 10
	end
	return 8
end

function M.active(rows: { number }, top_row: number): number?
	if #rows == 0 then
		return nil
	end
	for i = #rows, 1, -1 do
		if rows[i] <= top_row then
			return i
		end
	end
	return 1
end

export type Run = { x: string, b: boolean?, i: boolean?, c: boolean?, s: boolean?, a: string? }

local function block_runs(block: any, out: { Run })
	local t = block.t
	if t == "p" or t == "h" then
		for _, r in block.s do
			table.insert(out, { x = r.x, b = r.b or t == "h", i = r.i, c = r.c, s = r.s, a = r.a })
		end
	elseif t == "ul" or t == "ol" then
		for _, item in block.items do
			for _, child in item do
				block_runs(child, out)
			end
		end
		return
	else
		return
	end
	table.insert(out, { x = " " })
end

local function first_code_line(block: any): string?
	if block.t == "code" then
		for line in string.gmatch(block.text, "[^\n]+") do
			local trimmed = string.match(line, "^%s*(.-)%s*$") :: string
			if trimmed ~= "" then
				return trimmed
			end
		end
		return nil
	elseif block.t == "quote" then
		for _, child in block.b do
			local found = first_code_line(child)
			if found then
				return found
			end
		end
	elseif block.t == "ul" or block.t == "ol" then
		for _, item in block.items do
			for _, child in item do
				local found = first_code_line(child)
				if found then
					return found
				end
			end
		end
	end
	return nil
end

function M.preview(source: string, bytes: number?): { Run }
	local stop = math.min(#source, bytes or SOURCE_BYTES)
	while stop > 0 and stop < #source do
		local byte = string.byte(source, stop + 1)
		if byte < 0x80 or byte >= 0xC0 then
			break
		end
		stop -= 1
	end
	local blocks = ui.markdown(string.sub(source, 1, stop))
	local runs: { Run } = {}
	for _, block in blocks do
		block_runs(block, runs)
	end
	local blank = true
	for _, r in runs do
		if string.find(r.x, "%S") then
			blank = false
			break
		end
	end
	if blank then
		runs = {}
		for _, block in blocks do
			local line = first_code_line(block)
			if line then
				runs = { { x = line, c = true } }
				break
			end
		end
	end
	local out: { Run } = {}
	local space = false
	for _, run in runs do
		local text = {}
		for _, c in utf8.codes(run.x) do
			local ch = utf8.char(c)
			if string.find(ch, "^%s$") then
				space = #out > 0 or #text > 0
			else
				if space then
					if #text == 0 then
						table.insert(out, { x = " " })
					else
						table.insert(text, " ")
					end
					space = false
				end
				table.insert(text, ch)
			end
		end
		if #text > 0 then
			table.insert(out, { x = table.concat(text), b = run.b, i = run.i, c = run.c, s = run.s, a = run.a })
		end
	end
	return out
end

local function preview_text(source: string, size: string, color: any, lines: number, bytes: number?): Node?
	local runs = M.preview(source, bytes)
	if #runs == 0 then
		return nil
	end
	local props: { [any]: any } = {
		wrap = true,
		lines = lines,
		truncate = true,
		text_size = size,
		color = color,
		w_full = true,
	}
	for _, r in runs do
		local span: { [any]: any } = { r.x, literal = true }
		if r.b then
			span.weight = ui.raw(600, "semibold; a span's weight takes no token")
		end
		if r.i then
			span.italic = true
		end
		if r.s then
			span.strike = true
		end
		if r.c then
			span.font = look.code_family()
			span.bg = "$zeron.prose.code_wash"
			span.padding = { 2, 1 }
			span.radius = ui.raw(3.5, "rail.rs preview's inline code corner")
		end
		if r.a then
			span.underline = true
			span.underline_color = "$text.secondary"
		end
		table.insert(props, ui.span(span))
	end
	return ui.rich(props)
end

local function prompt_source(m: any): string
	local text = m.text or ""
	if string.find(text, "%S") then
		return text
	end
	local shown = m.attachments or {}
	if #shown == 0 then
		return text
	end
	local images = true
	for _, a in shown do
		if a.kind ~= "image" then
			images = false
		end
	end
	if #shown == 1 then
		return if images then "Attached image" else "Attached file"
	end
	return if images then `{#shown} attached images` else `{#shown} attached files`
end

local function trim_head(text: string): string?
	local first = string.find(text, "%S")
	if not first then
		return nil
	end
	local slice = string.sub(text, first, first + ROW_BYTES + 64)
	return string.match(slice, "^(.-)%s*$")
end

local function reply_source(messages: any, draft_state: any, row: number): string?
	local total = messages:len()
	for i = row + 1, total do
		local m = messages:at(i)
		if not m then
			continue
		end
		if m.role == "user" then
			return nil
		end
		if m.role == "assistant" then
			for _, b in m.blocks or {} do
				if b.kind == "text" and b.text then
					local out = trim_head(b.text)
					if out then
						return out
					end
				end
			end
			local draft = if draft_state then draft_state:peek() else nil
			local text = if draft and draft.id == m.id then draft.text else m.text
			if text then
				local out = trim_head(text)
				if out then
					return out
				end
			end
		end
	end
	return nil
end

export type Props = {
	messages: any,
	list: Ref,
	offset: State<number>,
	draft: any?,
	foot: (() -> number)?,
	gate: boolean?,
	name: string?,
	refocus: (() -> ())?,
}

local function MessageRail(props: Props): Node
	local messages = props.messages
	local list = props.list
	local offset = props.offset
	local function foot(): number
		return if props.foot then props.foot() else 0
	end
	local kept = if props.name then `.{props.name}` else ""
	local wide = ui.use_state(false)
	local box_h = ui.use_state(0)
	local hover = ui.use_state(0)
	local scroll = ui.use_state(0)
	local open = ui.use_state(false)
	local list_scroll = ui.use_state(0)
	local lit = ui.state(`message_rail.lit{kept}`, { first = 0, last = 0 })
	local EMPTY_TICKS: { ids: { string }, rows: { number }, at: { [string]: number } } = { ids = {}, rows = {}, at = {} }
	local cached_len = 0
	local cached_first: string? = nil
	local cached_last: string? = nil
	local cached_ticks = EMPTY_TICKS
	local ticks = ui.computed(function(): { ids: { string }, rows: { number }, at: { [string]: number } }
		if props.gate and not wide:get() then
			return EMPTY_TICKS
		end
		local total = messages:len()
		if total == 0 then
			cached_len, cached_first, cached_last, cached_ticks = 0, nil, nil, EMPTY_TICKS
			return EMPTY_TICKS
		end
		local first_m: any = messages:at(1)
		local first_id: string? = if first_m then first_m.id else nil
		if cached_len > 0 and total >= cached_len and first_id == cached_first then
			local prev_end: any = messages:at(cached_len)
			if prev_end and prev_end.id == cached_last then
				if total == cached_len then
					return cached_ticks
				end
				local added = false
				local ids, rows, at = cached_ticks.ids, cached_ticks.rows, cached_ticks.at
				for i = cached_len + 1, total do
					local m: any = messages:at(i)
					if m and m.role == "user" then
						if not added then
							ids = table.clone(ids)
							rows = table.clone(rows)
							at = table.clone(at)
							added = true
						end
						table.insert(ids, m.id)
						table.insert(rows, i)
						at[m.id] = #ids
					end
				end
				local last_m: any = messages:at(total)
				cached_len = total
				cached_last = if last_m then last_m.id else nil
				if added then
					cached_ticks = { ids = ids, rows = rows, at = at }
				end
				return cached_ticks
			end
		end
		local ids, rows, at = {}, {}, {}
		for i = 1, total do
			local m: any = messages:at(i)
			if m and m.role == "user" then
				table.insert(ids, m.id)
				table.insert(rows, i)
				at[m.id] = #ids
			end
		end
		local last_m: any = messages:at(total)
		cached_len = total
		cached_first = first_id
		cached_last = if last_m then last_m.id else nil
		cached_ticks = { ids = ids, rows = rows, at = at }
		return cached_ticks
	end)
	local ids = ui.computed(function(): { string }
		return ticks:get().ids
	end)
	local n = ui.computed(function(): number
		return #ticks:get().ids
	end)
	local function band(): number
		return box_h:get() - BAND_TOP - foot()
	end
	local function height(): number
		return M.height(n:get())
	end
	local function content(): number
		return height() + SLOT
	end
	local function window(): number
		return M.window(content(), band())
	end
	local scrolls = ui.computed(function(): boolean
		return content() > window() + 0.5
	end)
	local shown = ui.computed(function(): boolean
		return (not props.gate or wide:get()) and n:get() >= 2
	end)

	local followed = ""
	local function measure()
		local tk = ticks:peek()
		local count = #tk.ids
		if count == 0 then
			return
		end
		local list_el = list:peek()
		local first, last = 0, 0
		local top_row = 0
		local list_y = if list_el then list_el.y else nil
		if list_el and list_y ~= nil then
			local read_top = BAND_TOP + 0.5
			local view_top, view_bottom = BAND_TOP, (list_el.height or 0) - foot()
			for id, row in probe_rows[props.name or ""] or {} do
				local prompt = tk.at[id]
				if not prompt then
					continue
				end
				local before = row.before and row.before.el
				local after = row.after and row.after.el
				if before and after and before.mounted and after.mounted then
					local by = before.y
					local ay = after.y
					if by ~= nil and ay ~= nil then
						local top = (by :: number) - (list_y :: number)
						local bottom = (ay :: number) - (list_y :: number)
						local message_row = tk.rows[prompt]
						if top <= read_top and message_row and message_row > top_row then
							top_row = message_row
						end
						if bottom > view_top and top < view_bottom then
							first = if first == 0 then prompt else math.min(first, prompt)
							last = math.max(last, prompt)
						end
					end
				end
			end
		end
		if first == 0 then
			if top_row == 0 then
				local total = math.max(1, messages:len())
				local off = offset:peek()
				top_row = total
				if off < 1e9 / 2 then
					top_row = math.clamp(math.floor(off / 220) + 1, 1, total)
				end
			end
			local active = M.active(tk.rows, top_row) or 1
			first, last = active, active
		end
		local now = lit:peek()
		if now.first ~= first or now.last ~= last then
			lit:set { first = first, last = last }
		end
		if scrolls:peek() and hover:peek() == 0 and first > 0 then
			local key = `{tk.ids[first]}:{tk.ids[last]}`
			if key ~= followed then
				followed = key
				local h = M.height(count)
				local target = M.follow(scroll:peek(), M.window(h + SLOT, box_h:peek() - BAND_TOP - foot()), h + SLOT, M.offset(first, count, h), M.offset(last, count, h) + SLOT, EDGE_FADE)
				if math.abs(target - scroll:peek()) >= 0.5 then
					scroll:set(target)
				end
			end
		end
	end
	local cancel_measure: (() -> ())? = nil
	ui.on_cleanup(function() if cancel_measure then cancel_measure() end end)
	ui.effect(function()
		if cancel_measure then cancel_measure(); cancel_measure = nil end
		if not shown:get() then
			return
		end
		offset:get()
		probe_tick(props.name or ""):get()
		ticks:get()
		foot()
		box_h:get()
		cancel_measure = ui.after(0, function() cancel_measure = nil; measure() end)
	end)

	local function at_pointer(y: number): number
		local count = n:peek()
		return M.at(count, M.height(count), y - SLOT / 2) or 0
	end
	local pressed = 0
	local function go(ix: number)
		local tk = ticks:peek()
		local row = tk.rows[ix]
		local el = list:peek()
		if row and el then
			el:scroll_to_row(row, { align = "start" })
		end
	end

	local over_rail, over_panel = false, false
	local cancel_close: (() -> ())? = nil
	local panel_ref = ui.ref()
	local trigger_ref = ui.ref()
	local keyed = false
	local function close()
		local had = keyed
		keyed = false
		open:set(false)
		hover:set(0)
		if had and trigger_ref:peek() then
			trigger_ref:peek():focus { scroll = false }
		elseif had and props.refocus then
			props.refocus()
		elseif had then
			local el = panel_ref:peek()
			if el then
				el:blur()
			end
		end
	end
	local function settle_open()
		if cancel_close then
			cancel_close()
			cancel_close = nil
		end
		if over_rail or over_panel then
			if not open:peek() then
				open:set(true)
			end
			return
		end
		cancel_close = ui.after(CLOSE_MS, function()
			cancel_close = nil
			if not over_rail and not over_panel then
				close()
			end
		end)
	end
	local function fit(count: number, room: number): number
		return math.min(HEAD_H + count * ROW_H + PANEL_PAD * 2, MAX_PANEL_H, math.max(0, room - CARD_MARGIN * 2))
	end
	local function panel_h(): number
		return fit(n:get(), box_h:get())
	end
	local function list_h(): number
		return math.max(0, panel_h() - HEAD_H - PANEL_PAD * 2)
	end
	local function reveal(ix: number, center: boolean)
		local count = n:peek()
		local view = math.max(0, fit(count, box_h:peek()) - HEAD_H - PANEL_PAD * 2)
		local top = (ix - 1) * ROW_H
		local at = list_scroll:peek()
		if center then
			at = top - (view - ROW_H) / 2
		elseif top < at then
			at = top
		elseif top + ROW_H > at + view then
			at = top + ROW_H - view
		end
		at = math.clamp(at, 0, math.max(0, count * ROW_H - view))
		if math.abs(at - list_scroll:peek()) >= 0.5 then
			list_scroll:set(at)
		end
	end

	local function tick(id: string): Node
		local function distance(): number?
			local h = hover:get()
			if h == 0 then
				return nil
			end
			local p = ticks:get().at[id]
			return if p then math.abs(h - p) else nil
		end
		return ui.row {
			id = `message-rail-{id}`,
			w_full = true,
			h = SPACING,
			items = "center",
			ui.div {
				id = `message-rail-bar-{id}`,
				h = 2,
				rounded = ui.raw(1, "rail.rs tick"),
				w = function(): number
					return M.width(distance())
				end,
				bg = function(): string
					local p = ticks:get().at[id] or 0
					local l = lit:get()
					return if distance() == 0 or (p >= l.first and p <= l.last) then "$text.primary" else "$border.strong"
				end,
			},
		}
	end

	local function stack(): Node
		return ui.column {
			id = "message-rail-ticks",
			w_full = true,
			h = content,
			pt = ui.raw((SLOT - SPACING) / 2, "rail.rs: half a slot over the first tick"),
			pb = ui.raw((SLOT - SPACING) / 2, "rail.rs: half a slot under the last tick"),
			cursor = "pointer",
			ref = trigger_ref,
			focusable = true,
			role = "button",
			label = ui.t("ds.message_rail.open"),
			expanded = open,
			focus = require("@self/control").ring,
			on_key = function(e: any): boolean?
				if e.key == "Enter" or e.key == " " or e.key == "Space" or e.key == "ArrowDown" then
					open:set(true)
					keyed = true
					ui.after(0, function()
						local el = panel_ref:peek()
						if el then el:focus { scroll = false } end
					end)
					return true
				end
				return nil
			end,
			pointer_events = "auto",
			on_pointer_move = function(e: any)
				local ix = at_pointer(e.local_y)
				if hover:peek() ~= ix then
					hover:set(ix)
				end
				if ix > 0 and open:peek() then
					reveal(ix, false)
				end
				over_rail = true
				settle_open()
			end,
			on_hover = function(inside: boolean)
				over_rail = inside
				settle_open()
			end,
			on_press = function(e: any)
				pressed = at_pointer(e.local_y)
			end,
			on_click = function()
				local ix = if pressed > 0 then pressed else hover:peek()
				pressed = 0
				go(ix)
			end,
			ui.list {
				data = ids, key = function(id: string): string return id end,
				height = SPACING, virtualize = "ancestor", w_full = true,
				row = function(id: string): Node return tick(id) end,
			},
		}
	end

	local function row(id: string): Node
		local function ix(): number
			return ticks:get().at[id] or 0
		end
		local function ink(): string
			local p = ix()
			local l = lit:get()
			return if hover:get() == p or (p >= l.first and p <= l.last) then "$text.primary" else "$text.secondary"
		end
		local tk = ticks:peek()
		local at = tk.at[id]
		local r = if at then tk.rows[at] else nil
		local m: any = if r then messages:at(r) else nil
		local reply = if r then reply_source(messages, props.draft, r) else nil
		local prompt = if m then preview_text(prompt_source(m), "$font.size.sm", ink, 1, ROW_BYTES) else nil
		local said = if reply then preview_text(reply, "$font.size.xs", "$text.tertiary", 1, ROW_BYTES) else nil
		return ui.row {
			id = `message-rail-row-{id}`,
			w_full = true,
			h = ROW_H,
			px = "$space.2",
			gap = "$space.2",
			items = "start",
			pt = ui.raw(5, "the mockup's row inset"),
			rounded = "$radius.lg",
			cursor = "pointer",
			focus_on_press = false,
			bg = function(): string
				return if hover:get() == ix() then "$hover" else "#00000000"
			end,
			on_hover = function(inside: boolean)
				if inside and hover:peek() ~= ix() then
					hover:set(ix())
				end
			end,
			on_click = function()
				go(ix())
			end,
			ui.text {
				function(): string
					return tostring(ix())
				end,
				w = ui.raw(18, "room for three digits"),
				shrink = 0,
				tabular = true,
				align = "right",
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			},
			ui.column {
				grow = 1,
				min_w = 0,
				gap = ui.raw(1, "prompt over reply"),
				prompt or ui.div {},
				said,
			},
		}
	end

	local function panel(): Node
		local shell = glass.style({
			id = "message-rail-list",
			w = PANEL_W,
			h = panel_h,
			p = ui.raw(PANEL_PAD, "the mockup's panel inset"),
			rounded = "$radius.xl",
			pointer_events = "auto",
			ref = panel_ref,
			focusable = true,
			on_hover = function(inside: boolean)
				over_panel = inside
				settle_open()
			end,
			on_blur = function()
				keyed = false
				settle_open()
			end,
			on_key = function(e: any): boolean
				local count = n:peek()
				local now = hover:peek()
				if e.key == "ArrowDown" or e.key == "ArrowUp" then
					local step = if e.key == "ArrowDown" then 1 else -1
					local next = if now > 0 then math.clamp(now + step, 1, count) else lit:peek().first
					hover:set(next)
					reveal(next, false)
					return true
				elseif e.key == "Enter" and now > 0 then
					go(now)
					return true
				elseif e.key == "Escape" then
					over_rail, over_panel = false, false
					close()
					return true
				end
				return false
			end,
		}, "menu")
		table.insert(shell, ui.row {
			h = HEAD_H,
			px = "$space.2",
			items = "center",
			shrink = 0,
			text_size = "$font.size.xs",
			color = "$text.tertiary",
			ui.text { function(): string
				local count = n:get()
				return locale.s("workspace.prompts", { n = count })
			end },
		})
		local placed = false
		table.insert(shell, ui.list {
			id = "message-rail-list-scroll",
			on_resize = function()
				if not placed then
					placed = true
					local ix = hover:peek()
					reveal(if ix > 0 then ix else lit:peek().first, true)
				end
			end,
			w_full = true,
			h = list_h,
			height = ROW_H,
			overscan = 4,
			count = function(): number
				return n:get()
			end,
			offset = list_scroll,
			overscroll = "contain",
			fade = function(): { number }
				local at = list_scroll:get()
				return { if at > 0.5 then EDGE_FADE / 2 else 0, if at < n:get() * ROW_H - list_h() - 0.5 then EDGE_FADE / 2 else 0 }
			end,
			key = function(i: number): string
				return ticks:peek().ids[i] or tostring(i)
			end,
			row = function(id: string): Node
				return if ticks:peek().at[id] then row(id) else ui.div { w_full = true, h = ROW_H }
			end,
		})
		return ui.column(shell)
	end

	local function panel_top(): number
		local h = panel_h()
		local centre = BAND_TOP + band() / 2
		return math.clamp(centre - h / 2, CARD_MARGIN, math.max(CARD_MARGIN, box_h:get() - CARD_MARGIN - h))
	end

	return ui.div {
		absolute = true,
		left = 0,
		right = 0,
		top = 0,
		bottom = 0,
		pointer_events = "none",
		on_resize = function(size: { w: number, h: number })
			local on = M.visible(size.w)
			if wide:peek() ~= on then
				wide:set(on)
			end
			if math.abs(box_h:peek() - size.h) >= 0.5 then
				box_h:set(size.h)
			end
		end,
		ui.show(
			shown,
			function(): Node
				return ui.column {
					id = "message-rail",
					absolute = true,
					left = ui.raw(LEFT, "rail.rs: 16 in from the transcript's edge"),
					top = ui.raw(BAND_TOP, "rail.rs band top"),
					bottom = foot,
					w = HIT_WIDTH,
					justify = "center",
					pointer_events = "none",
					ui.presence(function(): string
						return if scrolls:get() then "scrolls" else "fits"
					end, function(kind: string): Node
						if kind == "fits" then
							return stack()
						end
						return ui.scroll {
							id = "message-rail-scroll",
							w_full = true,
							h = window,
							offset = scroll,
							overscroll = "contain",
							pointer_events = "auto",
							fade = function(): { number }
								local at = scroll:get()
								return { if at > 0.5 then EDGE_FADE else 0, if at < content() - window() - 0.5 then EDGE_FADE else 0 }
							end,
							stack(),
						}
					end, { w_full = true }),
				}
			end
		),
		ui.presence(function(): boolean?
			return if shown:get() and open:get() then true else nil
		end, function(): Node
			return ui.div {
				absolute = true,
				left = ui.raw(LEFT + HIT_WIDTH + 4, "rail.rs: the card 4 past the hit strip"),
				top = panel_top,
				pointer_events = "none",
				panel(),
			}
		end, {
			enter = motion.transition { opacity = { 0, 1 }, x = { -6, 0 }, duration = 140, ease = "out(3)" },
			exit = motion.transition { opacity = 0, x = -6, duration = 100, ease = "inQuad" },
		}),
	}
end

M.MessageRail = MessageRail

return M
