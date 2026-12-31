local locale = require("@ds/locale")
local ds = require("@ds")
local HoverCard = require("@ds/hover_card")
local PrivateText = require("@ds/private_text")
local Tooltip = require("@ds/tooltip")
local motion = require("@ds/motion")
local progress = require("@ds/progress")
local provider_card = require("@ds/provider_card")
local agents = require("@account/agents")
local route = require("@app/screens/shell/route")
local sidebar = require("@app/screens/shell/sidebar")

local catalog = ui.shared("chat.catalog", { state = "looking", harnesses = {}, models = {} } :: any)
local fallback = {
	codex = { label = "Codex", mark = "openai" },
	["claude-code"] = { label = "Claude Code", mark = "claude" },
}

-- Every round thing on the rail (an account's rings, the avatar) is one size: Zeron's rail control.
local GLYPH = 24

-- Rings show what's LEFT in a window, like a fuel gauge: a full green ring is a fresh window.
-- Outer ring: the session (5 h) window. Inner ring: the weekly one. One window, one ring.
local ONE = { r = 11, w = 2, mark = 14 }
local OUTER = { r = 11.25, w = 1.5 }
local INNER = { r = 8, w = 1.5 }
local PAIR_MARK = 10
-- What's left, by colour: plenty, getting low, nearly out.
local LOW, OUT = 0.4, 0.15

-- More accounts than this fold into a deck, as the open chats on reina-zeron's rail do
-- (screens/shell/rail_tabs.luau there): each account a card, 4 px apart and shrunk, the tightest in front.
-- A click on the deck slides them up to their places; leaving them, or picking one, folds them again.
local FOLD_OVER = 3
local DECK_STEP, DECK_SCALE, DECK_SHOWN = 4, 0.56, 3
local STAGGER = 25
local LINGER = 1500 -- ms outside the open accounts (and their hover card) before they fold back
local CARD_RADIUS = "$radius.xl"
-- The hover card, as reina-zeron's rail usage card: it stays while the pointer moves into it, and shows sooner.
local TIP_DELAY = 120
local TIP = { side = "right", align = "center", offset = 6 }
local BADGE = 12

-- Open only while in use: every launch and reload starts folded.
local opened = ui.state("workspace_usage_open", false)

type Window = { label: string, used: number }
type Usage = { id: string, label: string, mark: string?, plan: string?, email: string?, error: string?, windows: { Window }, resets: { [string]: number } }

local function left(w: Window?): number
	return if w then math.clamp(1 - w.used, 0, 1) else 1
end

local function ink(f: number): string
	return if f <= OUT then "$danger" elseif f <= LOW then "$warning" else "$success"
end

local function tone(f: number): progress.Tone
	return if f <= OUT then "danger" elseif f <= LOW then "warning" else "success"
end

-- The session window is the first; the weekly one is named so, or else the second.
local function pair(u: Usage): (Window?, Window?)
	local ws = u.windows
	local session = ws[1]
	local week: Window? = nil
	for i = 2, #ws do
		local l = string.lower(ws[i].label)
		if string.find(l, "week", 1, true) or string.find(l, "7", 1, true) then
			week = ws[i]
			break
		end
	end
	return session, week or ws[2]
end

local function lowest(u: Usage): number
	local session, week = pair(u)
	return math.min(left(session), left(week))
end

local function severity(u: Usage): number
	local f = lowest(u)
	return if f <= OUT then 2 elseif f <= LOW then 1 else 0
end

-- An account with a window used up: its agent is blocked until that window resets.
local function blocked(u: Usage): boolean
	for _, w in u.windows do
		if w.used >= 1 then
			return true
		end
	end
	return false
end

local function percent(f: number): string
	return `{math.floor(f * 100 + 0.5)}%`
end

local local_enabled: { [string]: boolean } = {}

-- When each window resets, by window label. The device's account list carries usage only; the provider
-- list (agents.now, this device's when it isn't targeting another) carries the session and week resets.
local function resets_of(now: any, id: string, account: any): { [string]: number }
	local out: { [string]: number } = {}
	for _, w in account.windows or {} do
		if type(w.resets) == "number" then out[w.label] = w.resets end
	end
	if now.target ~= nil and now.target ~= "" then
		return out
	end
	for _, a in now.list or {} do
		if a.id == id then
			for _, acc in a.accounts or {} do
				if acc.id == account.id then
					local u: any = { windows = account.windows }
					local session, week = pair(u)
					if session and out[session.label] == nil and acc.session_resets then
						out[session.label] = acc.session_resets
					end
					if week and out[week.label] == nil and acc.week_resets then
						out[week.label] = acc.week_resets
					end
				end
			end
		end
	end
	return out
end

local function usage(): { Usage }
	local now = agents.now:get()
	local local_now = now.target == nil or now.target == ""
	if local_now and now.list and #now.list > 0 then
		local fresh: { [string]: boolean } = {}
		for _, a in now.list do
			fresh[a.id] = a.enabled ~= false
		end
		local_enabled = fresh
	end
	local cat = catalog:get()
	local local_cat = cat.complete == true and (cat.device == nil or cat.device == "")
	local cat_listed: { [string]: boolean } = {}
	local names = table.clone(fallback) :: { [string]: any }
	if local_now then
		for _, a in now.list or {} do
			names[a.id] = { label = a.name, mark = a.mark }
		end
	end
	for _, harness in cat.harnesses or {} do
		names[harness.id] = harness
		cat_listed[harness.id] = true
	end
	local has_local_enabled = next(local_enabled) ~= nil
	local out: { Usage } = {}
	for id, accounts in agents.on_device:get()[""] or {} do
		if has_local_enabled then
			if local_enabled[id] == false then
				continue
			end
		elseif local_cat and not cat_listed[id] then
			continue
		end
		for _, account in accounts do
			if account.active and account.windows and #account.windows > 0 then
				local name = names[id] or {}
				table.insert(out, {
					id = id,
					label = name.label or id,
					mark = name.mark,
					plan = if account.plan ~= "" then account.plan else nil,
					email = if account.email ~= "" then account.email else nil,
					error = account.error,
					windows = account.windows,
					resets = resets_of(now, id, account),
				})
				break
			end
		end
	end
	-- The tightest first (the front of the stack, the top of the flyout), then by name.
	table.sort(out, function(a, b)
		local sa, sb = severity(a), severity(b)
		if sa ~= sb then
			return sa > sb
		end
		return a.label < b.label
	end)
	return out
end

local function open_usage()
	route.settings("providers")
end

-- Fresh numbers whenever the pointer comes to them, as reina-zeron's rail ring does.
local LOAD_COOLDOWN = 30000
local last_load_at = 0
local function refresh()
	agents.refresh_device("")
	local now = agents.now:peek()
	local is_local = now.target == nil or now.target == ""
	local t = ui.now()
	if is_local and t - last_load_at >= LOAD_COOLDOWN then
		last_load_at = t
		agents.load()
	end
end

local function fade(target: any): any
	return motion.tween(target, motion.hover())
end

-- The hover wash, eased in and out (an IconButton's snaps).
local function wash(shown: any, rounded: any): Node
	return ui.div {
		absolute = true,
		left = 0,
		right = 0,
		top = 0,
		bottom = 0,
		rounded = rounded,
		bg = "$hover",
		opacity = fade(shown),
		pointer_events = "none",
	}
end

-- A red "!" on a corner: an account (or one in the deck) has used a window up.
local function Badge(props: { [string]: any }): Node
	local p: { [any]: any } = {
		absolute = true,
		w = BADGE,
		h = BADGE,
		items = "center",
		justify = "center",
		rounded = "$radius.full",
		bg = "$danger",
		pointer_events = "none",
		ui.text { "!", text_size = "$font.size.xs", weight = "$font.weight.bold", color = "$zeron.destructive.text" },
	}
	for k, v in props do
		p[k] = v
	end
	return ui.row(p)
end

local function arc(c: any, ring: { r: number, w: number }, f: number)
	local mid = GLYPH / 2
	if f <= 0 then
		-- An empty window keeps a red track, so "out" still reads as red.
		c:stroke(ui.path():arc(mid, mid, ring.r, 0, 360), "$zeron.tone.danger.edge", ring.w)
		return
	end
	c:stroke(ui.path():arc(mid, mid, ring.r, 0, 360), "$border.strong", ring.w)
	c:stroke(ui.path():arc(mid, mid, ring.r, -90, 360 * f), ink(f), ring.w, { cap = "round" })
end

local function Rings(row: () -> Usage, item: Usage): Node
	local function paired(): boolean
		local _, week = pair(row())
		return week ~= nil
	end
	return ui.div {
		w = GLYPH,
		h = GLYPH,
		shrink = 0,
		relative = true,
		items = "center",
		justify = "center",
		ui.canvas {
			absolute = true,
			left = 0,
			top = 0,
			w = GLYPH,
			h = GLYPH,
			pointer_events = "none",
			draw = function(c)
				local session, week = pair(row())
				if week then
					arc(c, OUTER, left(session))
					arc(c, INNER, left(week))
				else
					arc(c, ONE, left(session))
				end
			end,
		},
		ui.presence(function(): string
			return if paired() then "pair" else "one"
		end, function(kind: string): Node
			local size = if kind == "pair" then PAIR_MARK else ONE.mark
			return ds.AgentMark { label = item.label, mark = item.mark, seed = item.id, size = size, bare = true }
		end),
	}
end

-- One account's hover card: each window with what's left, in Zeron's context-card shape.
type CardActs = { on_hover: (inside: boolean) -> (), gone: () -> boolean }

local function usage_card(row: State<Usage>, item: Usage, acts: CardActs): HoverCard.Props
	local windows = ui.computed(function(): { Window }
		return row:get().windows
	end)
	return {
		w = 232,
		hidden = acts.gone,
		-- The pointer inside the card counts as inside the accounts, so they don't fold under it.
		on_hover = acts.on_hover,
		p = "$space.1",
		gap = 0,
		ui.row {
			h = "$zeron.menu.heading",
			px = "$space.2",
			gap = "$space.2",
			items = "center",
			ds.AgentMark { label = item.label, mark = item.mark, seed = item.id, size = 14, bare = true },
			ui.text {
				function(): string
					return row:get().label
				end,
				grow = 1,
				min_w = 0,
				truncate = true,
				text_size = "$font.size.sm",
				weight = "$font.weight.medium",
				color = "$text.primary",
			},
			ui.text {
				function(): string
					return row:get().plan or ""
				end,
				shrink = 0,
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			},
		},
		ui.show(function(): boolean
			return row:get().email ~= nil
		end, ui.row {
			px = "$space.2",
			pb = "$space.1",
			PrivateText {
				function(): string
					return row:get().email or ""
				end,
				reveal = false,
				truncate = true,
				min_w = 0,
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			},
		}),
		ui.show(function(): boolean
			return row:get().error ~= nil
		end, ui.text {
			function(): string
				return row:get().error or ""
			end,
			px = "$space.2",
			pb = "$space.1",
			wrap = true,
			text_size = "$font.size.xs",
			color = "$warning",
		}),
		ui.each(windows, function(_: Window, _: number, w: State<Window>): Node
			local function f(): number
				return left(w:get())
			end
			return ui.column {
				px = "$space.2",
				pt = "$space.1",
				pb = "$space.2",
				gap = "$space.1",
				ui.row {
					gap = "$space.2",
					items = "center",
					ui.text {
						function(): string
							return w:get().label
						end,
						grow = 1,
						min_w = 0,
						truncate = true,
						text_size = "$font.size.xs",
						color = "$text.secondary",
					},
					ui.text {
						function(): string
							return locale.s("workspace.usage.left", { percent = percent(f()) })
						end,
						tabular = true,
						text_size = "$font.size.xs",
						weight = "$font.weight.medium",
						color = function(): string
							return ink(f())
						end,
					},
				},
				progress.ProgressBar {
					value = f,
					size = "thin",
					w_full = true,
					label = function(): string
						return w:get().label
					end,
					tone = function(): progress.Tone
						return tone(f())
					end,
				},
				ui.show(function(): boolean
					return row:get().resets[w:get().label] ~= nil
				end, function(): Node return ui.text {
					function(): string
						return provider_card.reset_words(row:get().resets[w:get().label]) or ""
					end,
					tabular = true,
					text_size = "$font.size.xs",
					color = "$text.tertiary",
				} end),
				ui.show(function(): boolean
					return w:get().used >= 1
				end, function(): Node return ui.text {
					function(): string
						return locale.s("workspace.usage.limit", { name = row:get().label })
					end,
					wrap = true,
					text_size = "$font.size.xs",
					color = "$danger",
				} end),
			}
		end, { key = function(w: Window): string return w.label end }),
	}
end

local function detail(u: Usage): string
	local parts = { u.label }
	for _, window in u.windows do
		table.insert(parts, locale.s("workspace.usage.window_left", { window = window.label, percent = percent(left(window)) }))
	end
	return table.concat(parts, " · ")
end

type Place = { at: number, from_bottom: number, n: number, deck: number, hidden: boolean }

-- One account: its rings, its card on hover, Providers on click. Folded, it's a card of the deck, so the
-- ones under it don't show through.
local Cell = ui.component(function(props: { size: number, step: number, item: Usage, row: State<Usage>, place: () -> Place, on_pick: () -> (), keep: (key: string, inside: boolean) -> (), keyboard_open: State<number> }): Node
	local size, item, row = props.size, props.item, props.row
	local button_ref = ui.ref()
	local over = ui.use_state(false)
	local clicked = ui.use_state(false)
	local folded = ui.use_state(if props.place().hidden then 1 else 0)
	local last_open = props.keyboard_open:peek()
	ui.effect(function()
		local request = props.keyboard_open:get()
		if request == last_open then return end
		last_open = request
		ui.after(0, function()
			if props.place().at == 0 then
				local el = button_ref:peek()
				if el then el:focus { scroll = false } end
			end
		end)
	end)
	local was_hidden = props.place().hidden
	ui.effect(function()
		local p = props.place()
		if p.hidden == was_hidden then
			return
		end
		was_hidden = p.hidden
		local target = if p.hidden then 1 else 0
		if motion.reduced_now() then folded:set(target); return end
		local params = motion.panel(target)
		params.delay = motion.ms(math.min(p.from_bottom, DECK_SHOWN) * STAGGER)
		anime.animate(folded, params)
	end)
	ui.on_cleanup(function()
		props.keep(`card:{item.id}`, false)
	end)
	local function open_top(): number
		return props.place().at * props.step
	end
	local function deck_top(): number
		local p = props.place()
		return (p.deck - 1 - math.min(p.from_bottom, p.deck - 1)) * DECK_STEP
	end
	return ui.div {
		absolute = true,
		left = 0,
		w = size,
		h = size,
		top = function(): number
			local f = folded:get()
			return open_top() + (deck_top() - open_top()) * f
		end,
		scale = function(): number
			return 1 - folded:get() * (1 - DECK_SCALE)
		end,
		opacity = function(): number
			return if props.place().from_bottom < DECK_SHOWN then 1 else 1 - folded:get()
		end,
		pointer_events = function(): any
			return if props.place().hidden then "none" else "auto"
		end,
		ui.button {
			id = `workspace-usage-{item.id}`,
			ref = button_ref,
			disabled = function(): boolean return props.place().hidden end,
			dim = false,
			aria_hidden = function(): boolean return props.place().hidden end,
			class = "workspace-usage",
			relative = true,
			w = size,
			h = size,
			shrink = 0,
			p = 0,
			items = "center",
			justify = "center",
			rounded = "$radius.lg",
			bg = "#00000000",
			hover = { bg = "#00000000" },
			active = { bg = "$pressed" },
			cursor = "pointer",
			label = function(): string
				return detail(row:get())
			end,
			-- The card itself, in no `ui.show`: its popup's window finds the box that takes its glass and
			-- shadow only a few boxes down, and plugins add boxes round what a `ui.show` shows.
			tooltip = HoverCard.Card(usage_card(row, item, {
				on_hover = function(inside: boolean)
					props.keep(`card:{item.id}`, inside)
				end,
				-- Once clicked, so it doesn't stand over the page it opened; back on the next hover.
				gone = function(): boolean
					return clicked:get()
				end,
			})),
			tooltip_placement = TIP,
			tooltip_interactive = true,
			tooltip_delay = TIP_DELAY,
			on_hover = function(inside: boolean)
				over:set(inside)
				if inside then
					refresh()
				else
					clicked:set(false)
				end
			end,
			on_click = function()
				clicked:set(true)
				props.on_pick()
				open_usage()
			end,
			ui.div {
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				rounded = CARD_RADIUS,
				-- Solid, not the window's glass: a card over the deck hides the ones under it.
				bg = "$zeron.menu.solid",
				border = 1,
				border_color = "$border.subtle",
				opacity = fade(ui.computed(function(): number
					return if props.place().hidden then 1 else 0
				end)),
				pointer_events = "none",
			},
			wash(ui.computed(function(): number
				return if over:get() and not props.place().hidden then 1 else 0
			end), "$radius.lg"),
			Rings(function(): Usage return row:get() end, item),
			ui.show(function(): boolean
				return blocked(row:get()) and not props.place().hidden
			end, Badge { id = `workspace-usage-{item.id}-limit`, top = ui.raw(1, "on the ring's corner, as reina-zeron's"), right = 0 }),
		},
	}
end)

local Zone = ui.component(function(props: { size: number, rows: State<{ Usage }> }): Node
	local size, rows = props.size, props.rows
	local gap = (ui.theme.get("zeron.list.gap") :: number?) or 4
	local step = size + gap
	-- Top to bottom, the tightest last: it sits over the avatar, and in front of the deck.
	local shown = ui.computed(function(): { Usage }
		local list = rows:get()
		local out: { Usage } = {}
		for i = #list, 1, -1 do
			table.insert(out, list[i])
		end
		return out
	end)
	local function n(): number
		return #rows:get()
	end
	local function stacked(): boolean
		return n() > FOLD_OVER
	end
	local function hidden(): boolean
		return stacked() and not opened:get()
	end
	local function deck(): number
		return math.min(n(), DECK_SHOWN)
	end
	local function open_h(): number
		return n() * size + math.max(n() - 1, 0) * gap
	end
	local function deck_h(): number
		return (deck() - 1) * DECK_STEP + size
	end
	local zone = ui.use_state(if hidden() then 1 else 0)
	local zone_hidden = hidden()
	ui.effect(function()
		local h = hidden()
		if h == zone_hidden then
			return
		end
		zone_hidden = h
		local target = if h then 1 else 0
		if motion.reduced_now() then zone:set(target) else anime.animate(zone, motion.panel(target)) end
	end)

	local function name(): string
		local held = 0
		for _, u in rows:get() do
			if blocked(u) then
				held += 1
			end
		end
		if held > 0 then
			return locale.s("workspace.usage.show_limited", { n = n(), held = held })
		end
		return locale.s("workspace.usage.show", { n = n() })
	end
	local function any_blocked(): boolean
		for _, u in rows:get() do
			if blocked(u) then
				return true
			end
		end
		return false
	end
	local deck_ref = ui.ref()
	local deck_over = ui.use_state(false)
	local folding: (() -> ())? = nil
	local function hold()
		if folding then
			folding()
			folding = nil
		end
	end
	local function fold()
		hold()
		opened:set(false)
		ui.after(0, function()
			local el = deck_ref:peek()
			if el then el:focus { scroll = false } end
		end)
	end
	ui.on_cleanup(hold)
	-- Where the pointer is that keeps the accounts open: the list itself, or one of their hover cards
	-- (drawn outside the list, so leaving the list for a card isn't leaving).
	local inside: { [string]: boolean } = {}
	local function keep(key: string, here: boolean)
		inside[key] = here or nil
		hold()
		if next(inside) == nil and opened:peek() then
			folding = ui.after(LINGER, function()
				folding = nil
				if next(inside) == nil then
					opened:set(false)
				end
			end)
		end
	end

	local keyboard_open = ui.use_state(0)
	local positions = ui.computed(function(): { [string]: Place }
		local list = shown:get()
		local out = {}
		local closed, count = hidden(), deck()
		for i, item in list do out[item.id] = { at = i - 1, from_bottom = #list - i, n = #list, deck = count, hidden = closed } end
		return out
	end)

	return ui.column {
		id = "workspace-usage",
		role = "group",
		label = locale.s("workspace.usage.title"),
		on_key = function(e: any): boolean?
			if e.key == "Escape" and opened:peek() then fold(); return true end
			return nil
		end,
		shrink = 0,
		items = "center",
		ui.div {
			id = "workspace-usage-list",
			relative = true,
			shrink = 0,
			w = size,
			on_hover = function(here: boolean)
				keep("list", here)
			end,
			h = function(): number
				local f = zone:get()
				return open_h() + (deck_h() - open_h()) * f
			end,
			ui.each(shown, function(item: Usage, _: number, row: State<Usage>): Node
				return Cell {
					size = size,
					step = step,
					item = item,
					row = row,
					on_pick = fold,
					keep = keep,
					keyboard_open = keyboard_open,
					place = function(): Place
						return positions:get()[row:get().id]
					end,
				}
			end, { key = function(item: Usage): string return item.id end }),
			ui.show(hidden, function(): Node return ui.button {
				id = "workspace-usage-deck",
				focus_on_press = false,
				ref = deck_ref,
				expanded = opened,
				p = 0,
				bg = "#00000000",
				focus = require("@ds/control").ring,
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				cursor = "pointer",
				rounded = "$radius.lg",
				label = name,
				tooltip = Tooltip { name },
				tooltip_placement = TIP,
				tooltip_delay = TIP_DELAY,
				on_hover = function(inside: boolean)
					deck_over:set(inside)
					if inside then
						refresh()
					end
				end,
				on_key = function(e: any): boolean?
					if e.key == "Enter" or e.key == "Space" or e.key == " " then
						hold()
						opened:set(true)
						keyboard_open:add(1)
						return true
					end
					return nil
				end,
				on_click = function()
					hold()
					deck_over:set(false)
					opened:set(true)
				end,
				wash(deck_over, "$radius.lg"),
			} end),
			ui.show(function(): boolean
				return hidden() and any_blocked()
			end, Badge { id = "workspace-usage-deck-limit", top = 0, right = 0, z = 300 }),
		},
	}
end)

return function(size: number): Node
	local rows = ui.computed(usage)
	ui.effect(function()
		agents.watch_device("")
		local now = agents.now:peek()
		if (now.target == nil or now.target == "") and #(now.list or {}) == 0 then
			agents.load()
		end
	end)
	return ui.column {
		id = "workspace-account-controls",
		shrink = 0,
		items = "center",
		gap = "$zeron.list.gap",
		ui.show(function(): boolean return #rows:get() > 0 end, Zone { size = size, rows = rows }),
		ui.show(function(): boolean return #rows:get() == 0 end, ds.IconButton {
			id = "workspace-usage-empty",
			label = locale.s("workspace.usage.title"),
			icon = "clock-circle",
			w = size,
			h = size,
			tooltip_side = "right",
			on_click = open_usage,
		}),
		ds.IconButton {
			id = "workspace-account",
			label = ui.t("settings.profile.title"),
			w = size,
			h = size,
			tooltip_side = "right",
			lit = sidebar.account.user_open,
			on_click = sidebar.account.on_user,
			ui.presence(function(): string? return sidebar.user().id or "local" end, function(id: string): Node
				if id == "local" then
					return ds.Icon { name = "user-rounded", size = 18 }
				end
				return ds.Avatar { seed = id, size = GLYPH, src = function(): string? return sidebar.user().avatar end }
			end),
		},
		ds.IconButton {
			id = "workspace-settings",
			label = ui.t("ds.sidebar.settings"),
			icon = "settings",
			w = size,
			h = size,
			tooltip_side = "right",
			lit = sidebar.account.settings_open,
			on_click = function()
				route.settings("general")
			end,
		},
	}
end
