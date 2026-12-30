--!strict

local ds = require("@ds")
local Dictation = require("@app/screens/chat/dictation")
local QuoteSide = require("@app/screens/chat/quote_side")
local T = require("@ds/transcript")
local branching = require("@app/screens/chat/branching")
local FileCards = require("@app/screens/chat/file_cards")
local FileLinks = require("@app/screens/chat/file_links")
local lanes = require("@app/screens/chat/lanes")
local TurnGlue = require("@app/screens/chat/turn_glue")
local store = require("@app/screens/chat/store")
local model_switch = require("@app/screens/chat/model_switch")
local prefs = require("@app/screens/settings/prefs")
local locale = require("@ds/locale")
local sessions = require("@account/sessions")
local kids = require("@app/screens/shell/kids")
local Hidden = require("@account/hidden_models")
local Favorites = require("@account/model_favorites")
local route = require("@app/screens/shell/route")
local Where = require("@app/screens/chat/where")
local Dock = require("@app/screens/chat/dock")
local CloudTray = require("@app/screens/chat/cloud_tray")
local LinkNotice = require("@app/screens/chat/link_notice")
local ReplyImages = require("@app/screens/chat/reply_images")
local LaneLinks = require("@app/screens/chat/links/lane")
local boundary = require("@app/screens/shell/boundary")
local Quote = require("@ds/quote")
local Draft = require("@ds/draft_text")
local ComposerAtoms = require("@ds/composer_atoms")
local Shared = require("@app/screens/chat/shared")
local Asks = require("@app/screens/chat/asks")
local Carried = require("@app/screens/chat/carried")
local Completions = require("@app/screens/chat/completions")
local Find = require("@app/screens/chat/find")
local Invocations = require("@app/screens/chat/invocations")
local ZeronCommands = require("@app/screens/chat/zeron_commands")
local look = require("@app/screens/shell/project_look")
local Appshots = require("@app/screens/chat/appshots")
local DropOverlay = require("@ds/drop_overlay")
local MessageRail = require("@ds/message_rail")

local function same(a: any, b: any): boolean
	if a == b then
		return true
	end
	if type(a) ~= "table" or type(b) ~= "table" then
		return false
	end
	for k, v in a do
		if not same(v, b[k]) then
			return false
		end
	end
	for k in b do
		if a[k] == nil then
			return false
		end
	end
	return true
end

local M = {}

local function row_of(chat: string?): any
	if not chat then
		return nil
	end
	for _, list in sessions.now:get().children or {} do
		for _, c in list do
			if c.id == chat then
				return c
			end
		end
	end
	return nil
end

local function thread(tab: any): boolean
	local row = if tab.kind == "side_chat" then row_of(tab.chat) else nil
	return row ~= nil and kids.is_child_thread(row)
end

function M.title(tab: any): string
	local row = if tab.kind == "side_chat" then row_of(tab.chat) else nil
	if row and row.title and row.title ~= "" then
		return row.title
	end
	if tab.title and tab.title ~= "" then
		return tab.title
	end
	return locale.s(if tab.kind == "subagent" then "chat.lane_tab.subagent" elseif thread(tab) then "chat.lane_tab.child_thread" else "chat.lane_tab.side_chat")
end

function M.icon(tab: any): string
	return if thread(tab) then "bot" else "side-chat"
end

local function project_of(tab: any, picked: State<string?>): any
	local chat = tab.chat
	local parent = lanes.unsent:get()[chat]
	local id: string? = nil
	if parent then
		id = picked:get()
	else
		local s = lanes.view(tab.id).session:get()
		if s and s.id == chat and s.harness then
			id = s.project
			parent = nil
		else
			local row = row_of(chat)
			parent = if row then row.parent else nil
		end
	end
	local now = sessions.now:get()
	if not id and parent then
		for _, c in now.chats do
			if c.id == parent then
				id = c.project
			end
		end
	end
	for _, p in now.projects do
		if p.id == id then
			return p
		end
	end
	return nil
end

function M.tile(tab: any): Node
	local picked = ui.state(`chat_lane_project_{tab.chat}`, nil :: string?)
	return ui.presence(function(): string
		if thread(tab) then
			return "\0thread"
		end
		local p = project_of(tab, picked)
		return if p then p.id else ""
	end, function(which: string): Node
		if which == "\0thread" then
			return ds.Tile { size = 20, inside = ds.Icon { name = "bot", size = 14 } }
		end
		if which == "" then
			return ds.Tile { size = 20, inside = ds.Icon { name = "side-chat", size = 14 } }
		end
		return ds.Tile {
			size = 20,
			label = function(): string?
				local p = project_of(tab, picked)
				return if p then p.name else nil
			end,
			hue = function(): string?
				local p = project_of(tab, picked)
				return if p then look.of(p).hue else nil
			end,
			src = function(): string?
				local p = project_of(tab, picked)
				return if p then look.of(p).src else nil
			end,
			emoji = function(): string?
				local p = project_of(tab, picked)
				return if p then look.of(p).emoji else nil
			end,
			project = function(): string?
				local p = project_of(tab, picked)
				return if p then p.id else nil
			end,
		}
	end, { w = 20, h = 20, shrink = 0 })
end

local TAB_STATES: { [string]: boolean } = { approval = true, input = true, working = true, connecting = true }
function M.state(tab: any): string?
	local row = row_of(tab.chat)
	local kind = if row then row.status else nil
	return if kind and TAB_STATES[kind] then kind else nil
end

local finders: { [string]: any } = {}
local pickers: { [string]: State<number> } = {}
local focusers: { [string]: State<number> } = {}
local composing: { [State<number>]: {} } = {}

function M.open_find(tab: any): boolean
	local find = finders[tab.id]
	return find ~= nil and find.open()
end

function M.open_model(tab: any): boolean
	local picker = pickers[tab.id]
	if not picker then
		return false
	end
	picker:add(1)
	return true
end

function M.focus_composer(tab: any): boolean
	local focus = focusers[tab.id]
	if not focus or not composing[focus] then
		return false
	end
	focus:add(1)
	return true
end

local function composer(chat: string, view: any, name: string, focus: State<number>, open_model: State<number>, split: boolean?, focused: (() -> boolean)?, own_draft: State<string>?, own_atoms: State<{ ComposerAtoms.AtomEntry }>?, dock_target: State<number>?, home_session: () -> string?): Node
	QuoteSide.bind_focus(chat, focus)
	local draft = if not split and own_draft then own_draft else ui.state(if split then `chat_split_draft_{chat}` else `chat_lane_draft_{chat}`, "")
	local atoms = if not split and own_atoms then own_atoms else ui.state(if split then `chat_split_atoms_{chat}` else `chat_lane_atoms_{chat}`, {} :: { ComposerAtoms.AtomEntry })
	local carried = ui.use_state({} :: { any })
	ui.effect(function()
		carried:set(Shared.cargo_of(chat))
		local updated, changed = Shared.sync_cargo_atoms(chat, ComposerAtoms.live(atoms))
		if changed then
			ComposerAtoms.apply(draft, atoms, draft:peek(), updated)
		end
	end)
	local quotes = ui.state(`chat_lane_quotes_{chat}`, {} :: { [string]: string })
	local snap = ui.use_state(0)
	if split and focused then
		local was = focused()
		ui.effect(function()
			local now = focused()
			if now ~= was then
				was = now
				snap:set(snap:peek() + 1)
			end
		end)
	end
	local function remove_carried(cid: string)
		Shared.remove_cargo_of(chat, cid)
		if not split then
			local next_text, next_atoms, changed = ComposerAtoms.remove_by_cargo(draft:peek(), ComposerAtoms.live(atoms), cid)
			if changed then
				ComposerAtoms.apply(draft, atoms, next_text, next_atoms)
			end
		end
	end
	local chosen = if split then ui.use_state({} :: { [string]: boolean }) else ui.state(`chat_lane_chosen_{chat}`, {} :: { [string]: boolean })
	if split then
		local pulled, pushed, known = nil :: number?, nil :: number?, -1
		local function shadowed(): boolean
			return focused ~= nil and focused()
		end
		ui.effect(function()
			if shadowed() then
				return
			end
			Shared.track_draft_of(chat)
			local echo = pushed
			pushed = nil
			local size = Shared.draft_size_of(chat)
			if echo ~= nil and size == echo then
				return
			end
			local d = Shared.draft_of(chat)
			if size ~= known or draft:peek() ~= d.text or #ComposerAtoms.live(atoms) ~= #d.atoms then
				pulled, known = size, size
				ComposerAtoms.apply(draft, atoms, d.text, d.atoms)
			end
			chosen:set(d.chosen)
		end)
		local first = true
		ui.effect(function()
			if shadowed() then
				return
			end
			local size = Draft.size(draft)
			known = size
			local echo = pulled
			pulled = nil
			if echo ~= nil and size == echo then
				return
			end
			local text = draft:peek()
			if first then
				first = false
				if Shared.draft_of(chat).text == text then
					return
				end
			end
			pushed = size
			Shared.set_draft_of(chat, "text", text)
		end)
		ui.effect(function()
			if shadowed() then
				return
			end
			local picked = chosen:get()
			if Shared.chosen_of(chat) ~= picked then
				Shared.set_draft_of(chat, "chosen", picked)
			end
		end)
	end
	local notice = ui.use_state(nil :: any)
	local asks = Asks.bind {
		id = function(): string?
			return chat
		end,
		session = function(): any
			return view.session:get()
		end,
		chosen = chosen,
		asked = ui.state(`chat_split_asked_{chat}`, nil :: any),
		name = name,
		say = function(tone: string, key: string)
			notice:set({ tone = tone, text = locale.s(key), dismissable = true })
		end,
	}
	local made = {}
	composing[focus] = made
	ui.on_cleanup(function()
		if composing[focus] == made then
			composing[focus] = nil
		end
	end)
	local tray = ui.state(`chat_split_tray_{chat}`, nil :: any)
	local session = view.session
	local machine = CloudTray.bind {
		chat = function(): string?
			return chat
		end,
		device = function(): string?
			local s = session:get()
			return s and s.device
		end,
		running = function(): boolean
			local s = session:get()
			return s ~= nil and s.running == true
		end,
	}
	local editing = ui.state(`chat_lane_editing_{chat}`, nil :: { item: string, aside: string, aside_cargo: { any }?, aside_atoms: { any }? }?)
	local edits = Asks.queue_edits {
		id = function(): string?
			return chat
		end,
		text = draft,
		atoms = atoms,
		editing = editing,
		focus = function()
			focus:add(1)
		end,
		say = function(tone: string, key: string)
			notice:set({ tone = tone, text = locale.s(key), dismissable = true })
		end,
		cargo = function(): { any }
			return Shared.peek_cargo(chat)
		end,
		set_cargo = function(list: { any })
			Shared.set_cargo_of(chat, list)
		end,
	}
	if not split then
		ui.effect(function()
			local e = editing:get()
			local s = session:get()
			if not e or not s or s.state == "loading" then
				return
			end
			for _, row in s.queue or {} do
				if row.id == e.item and not row.editing then
					ui.batch(function()
						editing:set(nil)
						ComposerAtoms.apply(draft, atoms, e.aside, e.aside_atoms or {})
						if e.aside_cargo then
							Shared.set_cargo_of(chat, e.aside_cargo)
						end
					end)
				end
			end
		end)
	end
	local running = ui.computed(function(): boolean
		local s = session:get()
		return s ~= nil and s.running == true
	end)
	local model = ui.state(`chat_lane_model_{chat}`, nil :: string?)
	local effort = ui.state(`chat_lane_effort_{chat}`, nil :: string?)
	local access = ui.state(`chat_lane_access_{chat}`, nil :: string?)
	local project = ui.state(`chat_lane_project_{chat}`, nil :: string?)
	local device = ui.state(`chat_lane_device_{chat}`, nil :: string?)
	local checkout = ui.state(`chat_lane_checkout_{chat}`, nil :: string?)
	local fast = ui.state(`chat_lane_fast_{chat}`, false)
	local options = ui.state(`chat_lane_options_{chat}`, nil :: { [string]: any }?)
	local plan = ui.state(`chat_lane_plan_{chat}`, false)
	local branch = ui.state(`chat_lane_branch_{chat}`, nil :: string?)
	local seed = ui.state(`chat_lane_place_{chat}`, nil :: { [string]: any }?)
	local function unsent(): boolean
		return lanes.unsent:get()[chat] ~= nil
	end
	local function parent_of(): (any?, any?)
		local parent = if lanes.unsent:get()[chat] then lanes.side_source(chat) else nil
		if not parent then
			return nil, nil
		end
		local row: any = nil
		local now = sessions.now:get()
		for _, list in { now.chats, now.archived or {} } do
			for _, c in list do
				if c.id == parent then row = c end
			end
		end
		for _, list in now.children or {} do
			for _, c in list do
				if c.id == parent then row = c end
			end
		end
		local open = lanes.session_of(parent)
		return row, open
	end
	local function as_made(): (string?, string?, string?, string?)
		local s = session:get()
		if s and s.configured == true then
			return s.harness, s.model, s.effort, s.access
		end
		local row, open = parent_of()
		if open and open.configured == true then
			return open.harness, open.model, open.effort, open.access
		end
		if row then
			local m = row.model
			if m and row.harness and not string.find(m, "/", 1, true) then
				m = `{row.harness}/{m}`
			end
			return row.harness, m, nil, nil
		end
		return nil, nil, nil, nil
	end
	local seeded = ui.state(`chat_lane_seeded_{chat}`, {} :: { [string]: any })
	ui.effect(function()
		local harness, want, eff, acc = as_made()
		if not unsent() then acc = acc or "full" end
		if harness and (not want or unsent()) then
			want = Hidden.seed(store.catalog:get().models, harness, want)
		end
		local was = seeded:peek()
		local now = table.clone(was)
		local first = next(was) == nil
		if want then
			if model:peek() == was.model and model:peek() ~= want then
				model:set(want)
			end
			now.model = want
		end
		local made = session:get()
		if not made or made.configured ~= true then
			local _, open = parent_of()
			made = if open and open.configured == true then open else nil
		end
		if not unsent() or made then
			if effort:peek() == was.effort and effort:peek() ~= eff then
				effort:set(eff)
			end
			now.effort = eff
			if access:peek() == was.access and access:peek() ~= acc then
				access:set(acc)
			end
			now.access = acc
		end
		for key, st in { fast = fast, options = options, plan = plan } :: { [string]: any } do
			local v = if made then made[key] else nil
			local before = if was[key] ~= nil then was[key] elseif key == "options" then nil else false
			if v ~= nil and (first or same(st:peek(), before)) and not same(st:peek(), v) then
				st:set(v)
			end
			now[key] = v
		end
		if not same(now, was) then
			seeded:set(now)
		end
	end)
	ui.effect(function()
		if not unsent() or seed:peek() ~= nil then
			return
		end
		local row, open = parent_of()
		row = row or open
		if not row then
			return
		end
		local place = {
			project = row.project or Where.NO_PROJECT,
			device = row.device,
			checkout = "local",
			branch = row.branch,
		}
		local at = lanes.starts:peek()[chat]
		local start_project = if at and at.project then at.project elseif at and at.device and at.device ~= place.device then nil else place.project
		local start_device = if at and at.device then at.device else place.device
		local moved = start_project ~= place.project or start_device ~= place.device
		project:set(start_project)
		device:set(start_device)
		checkout:set(place.checkout)
		branch:set(if moved then nil else place.branch)
		seed:set(place)
	end)
	local where = Where.bind {
		device = device,
		project = project,
		checkout = checkout,
		branch = branch,
		active = unsent,
		slot = `lane.{chat}`,
		remember = false,
	}
	local devices = ui.computed(function(): { any }
		local out = {}
		for _, d in where.devices:get() do
			if not d.cloud then
				table.insert(out, d)
			end
		end
		return out
	end)
	local function branch_fixed(): any
		if unsent() then
			return nil
		end
		local s = session:get()
		local function project_row(id: string?): any?
			for _, p in sessions.projects:get() do
				if p.id == id then
					return p
				end
			end
			return nil
		end
		if not s or s.harness == nil then
			local p = project_row(project:get())
			return {
				name = branch:get(),
				worktree = checkout:get() == "worktree",
				project = if p then p.name else nil,
				hue = if p then (route.look(p.id) or { hue = route.hue(p.id) }).hue else nil,
				src = if p then (route.look(p.id) or {}).src else nil,
				emoji = if p then (route.look(p.id) or {}).emoji else nil,
			}
		end
		local p = project_row(s.project)
		local on: string? = nil
		for _, d in sessions.devices:get() do
			if d.id == s.device then
				on = d.name
			end
		end
		return {
			device = on,
			name = s.branch,
			worktree = p ~= nil and s.cwd ~= nil and s.cwd ~= p.path,
			project = if p then p.name else nil,
			hue = if p then (route.look(p.id) or { hue = route.hue(p.id) }).hue else nil,
			src = if p then (route.look(p.id) or {}).src else nil,
			emoji = if p then (route.look(p.id) or {}).emoji else nil,
		}
	end
	local function picks(): { [string]: any }
		local m = model:peek()
		local out: { [string]: any } = { model = m, effort = effort:peek(), access = access:peek(), fast = fast:peek(), options = options:peek(), plan = plan:peek() }
		for _, c in store.catalog:peek().models do
			if c.value == m then
				out.harness = c.harness
			end
		end
		if not out.harness and type(m) == "string" then
			out.harness = string.match(m, "^([^/]+)/")
		end
		return out
	end
	local function place(): { [string]: any }?
		local was = seed:peek()
		if
			was
			and project:peek() == was.project
			and device:peek() == was.device
			and checkout:peek() == was.checkout
			and branch:peek() == was.branch
		then
			return nil
		end
		return where.plan() :: any
	end
	if lanes.take_keys:peek()[chat] then
		ui.on_mount(function()
			local left = table.clone(lanes.take_keys:peek())
			left[chat] = nil
			lanes.take_keys:set(left)
			-- Wait until the mounted composer can receive focus.
			ui.after(0, function() focus:add(1) end)
		end)
	end
	local accounts = Shared.model_accounts(function(): string?
		if unsent() then
			return device:get()
		end
		local s = session:get()
		return if s then s.device else nil
	end)
	local function run_command(command: string, arg: string?)
		if command == "side" then
			if not lanes.takes_side(chat) then return end
			local handoff: any = nil
			if arg then
				local raw = draft:peek()
				local start = string.match(raw, "^/[%w%./_:%-]+%s+()") or 1
				local shifted = ComposerAtoms.shift(ComposerAtoms.live(atoms), -ComposerAtoms.char_len(string.sub(raw, 1, start - 1)))
				local kept = {}
				for _, atom in shifted do
					if atom.from >= 0 and atom.to <= ComposerAtoms.char_len(arg) then table.insert(kept, atom) end
				end
				handoff = { text = arg, atoms = kept, quotes = quotes:peek(), cargo = Shared.take_cargo_of(chat), send = true }
			end
			lanes.new_side_chat(home_session(), nil, { source = lanes.side_source(chat), handoff = handoff })
			ui.batch(function()
				draft:set("")
				atoms:set({})
				if arg then quotes:set({}) end
			end)
		elseif command == "model" then
			open_model:add(1)
		else
			ZeronCommands.run(command, if unsent() then nil else chat)
		end
	end
	local completions = if split
		then nil
		else Completions.bind {
			key = `chat_lane_{chat}`,
			text = draft,
			agent = function(): string?
				return Completions.agent_of(model:get(), if unsent() then nil else session:get())
			end,
			target = function(): any
				if unsent() then
					local p = project:get()
					return if p and p ~= Where.NO_PROJECT then { space = p, device = device:get() } else nil
				end
				local s = session:get()
				return { chat = chat, device = if s then s.device else nil }
			end,
			files = function(): any
				if unsent() then
					local p = project:peek()
					return if p and p ~= Where.NO_PROJECT then { space = p, device = device:peek() } else nil
				end
				local s = session:peek()
				return { chat = chat, device = if s then s.device else nil }
			end,
			takes_side = function(): boolean
				return lanes.takes_side(chat)
			end,
			in_chat = function(): boolean
				return not unsent()
			end,
			run = run_command,
			cargo = function(): { any }
				return carried:get()
			end,
			chat = function(): string?
				return chat
			end,
		}
	local dictation = Dictation.bind(draft, function(): string
		local edit = editing:get()
		return `{chat}|{name}|{if edit then edit.item else ""}`
	end, function(): boolean
		local current = session:get()
		return asks.question:get() ~= nil or asks.approval:get() ~= nil
			or (current ~= nil and (current.state == "missing" or current.state == "offline"))
			or (focused ~= nil and not focused())
	end, name)
	-- Another model on a chat with history asks first (screens/chat/model_switch).
	local picker_model, switch_dialog = model_switch.bridge(`lane.{chat}`, {
		model = model,
		effort = effort,
		history = function(): boolean?
			if unsent() or session:peek() == nil then
				return nil
			end
			local s: any = session:peek()
			return model_switch.has_history(view.messages:peek(), running:peek(), s.state == "ready")
		end,
		land = function()
			ui.after(160, function()
				focus:add(1)
			end)
		end,
		back = function()
			open_model:add(1)
		end,
	})
	local function on_send(text: string, from_handoff: boolean?)
		if editing:peek() then
			edits.finish("commit")
			return
		end
		if not from_handoff and not lanes.takes_side(chat) and not (row_of(chat) and kids.is_child_thread(row_of(chat))) then
			local side = ZeronCommands.of_text(draft:peek(), ZeronCommands.rows({}, true, true))
			if side == "side" then
				local held = ComposerAtoms.live(atoms)
				-- The composer clears its value after on_send returns.
				ui.after(0, function() ComposerAtoms.apply(draft, atoms, text, held) end)
				return
			end
		end
		local command: string? = nil
		local arg: string? = nil
		if completions and not from_handoff then command, arg = completions.command_of(draft:peek()) end
		if command == "side" then
			run_command(command, arg)
			return
		end
		if command then
			ui.batch(function()
				draft:set("")
				atoms:set({})
			end)
			run_command(command)
			return
		end
		local said_quotes = quotes:peek()
		local said_atoms = ComposerAtoms.live(atoms)
		local encoded = ComposerAtoms.encode(text, said_atoms)
		local words = string.match(Quote.expand(encoded, Quote.kept(encoded, said_quotes)), "^%s*(.-)%s*$") or ""
		if words == "" and #carried:peek() == 0 then
			return
		end
		local is_unsent = lanes.unsent:peek()[chat] ~= nil
		if is_unsent and where.blocked:peek() then
			notice:set({ tone = "danger", text = where.blocked:peek(), dismissable = true })
			return
		end
		ui.batch(function()
			draft:set("")
			atoms:set({})
			quotes:set({})
		end)
		notice:set(nil)
		local chips = Shared.take_cargo_of(chat)
		local pack = Carried.pack(chips, words, words)
		local typed = Carried.settle(Invocations.encode(pack.typed), chips)
		local prompt = Carried.text(typed, pack)
		local queued = not is_unsent and running:peek()
		local req: { [string]: any } = picks()
		req.attachments = pack.attachments
		req.appshots = Appshots.of_cargo(chips)
		local optimistic: string? = nil
		local function failed(err: any)
			ui.batch(function()
				local current = draft:peek()
				local restored = table.clone(said_atoms)
				if current ~= "" then
					local shifted = ComposerAtoms.shift(ComposerAtoms.live(atoms), ComposerAtoms.char_len(text .. "\n\n"))
					for _, atom in shifted do table.insert(restored, atom) end
				end
				ComposerAtoms.apply(draft, atoms, text .. (if current ~= "" then "\n\n" .. current else ""), restored)
				local merged = table.clone(said_quotes)
				for line, quote in quotes:peek() do merged[line] = quote end
				quotes:set(merged)
				if optimistic and lanes.unsent:peek()[chat] then
					local index = view.messages:index_of("id", optimistic)
					if index then view.messages:remove(index) end
				end
			end)
			Shared.restore_cargo_of(chat, chips)
			local why = if type(err) == "table" or type(err) == "userdata" then err.message elseif type(err) == "string" then err else nil
			notice:set({
				tone = "danger",
				text = if is_unsent and why then why else locale.s("chat.lane_tab.didnt_send"),
				dismissable = true,
			})
		end
		if queued then
			req.session, req.text = chat, prompt
			store.send(req :: any):after(function() end, failed)
			return
		end
		local mid = store.new_id()
		optimistic = mid
		req.message_id = mid
		local catalog = store.catalog:peek()
		local from_h = T.session_harness(catalog, session:peek())
		local to_h = req.harness or (if type(req.model) == "string" then string.match(req.model, "^([^/]+)/") else nil)
		local sw = if not is_unsent then T.switch_row(catalog, from_h, to_h, mid) else nil
		local sent: any = nil
		T.send(function()
			local here = view.messages:index_of("id", mid) ~= nil
			if not here then
				if sw and view.messages:len() > 0 then
					local tail = view.messages:at(view.messages:len())
					if (not tail or tail.role ~= "switch") and view.messages:index_of("id", sw.id) == nil then
						view.messages:push(sw)
					end
				end
				view.messages:push { id = mid, role = "user", text = typed, attachments = Carried.shown(pack), waiting = "sending" }
			end
		end, mid, name)
		if is_unsent then
			sent = lanes.send_first(chat, prompt, req, place())
		else
			req.session, req.text = chat, prompt
			sent = store.send(req :: any)
		end
		sent:after(function() end, failed)
	end
	local pending = ui.use_state(false)
	local handed: any = nil
	ui.on_mount(function()
		local handoff = lanes.handoff:peek()[chat]
		if not handoff then return end
		handed = handoff
		local left = table.clone(lanes.handoff:peek())
		left[chat] = nil
		lanes.handoff:set(left)
		ui.batch(function()
			ComposerAtoms.apply(draft, atoms, handoff.text, handoff.atoms or {})
			quotes:set(handoff.quotes or {})
			Shared.set_cargo_of(chat, handoff.cargo or {})
			pending:set(handoff.send == true)
		end)
	end)
	ui.effect(function()
		local chosen = model:get()
		local ready_access = access:get() ~= nil
		local text, entries, attached, files = draft:get(), atoms:get(), quotes:get(), Shared.cargo_of(chat)
		if pending:get() and handed and (text ~= handed.text or not ComposerAtoms.same(entries, handed.atoms or {}) or not same(attached, handed.quotes or {}) or not same(files, handed.cargo or {})) then
			pending:set(false)
			return
		end
		if pending:get() and ready_access and chosen and chosen ~= "" and (not unsent() or seed:get() ~= nil) then
			ui.after(0, function()
				if not pending:peek() then return end
				pending:set(false)
				if not handed or draft:peek() ~= handed.text or not ComposerAtoms.same(ComposerAtoms.live(atoms), handed.atoms or {}) or not same(quotes:peek(), handed.quotes or {}) or not same(Shared.peek_cargo(chat), handed.cargo or {}) then return end
				on_send(draft:peek(), true)
			end)
		end
	end)
	return ui.column { w_full = true, switch_dialog, ds.Composer {
		dictation = dictation,
		on_sizes = if dock_target
			then function(sizes: ds.ComposerSizes)
				if math.abs(dock_target:peek() - sizes.target) > 0.01 then
					dock_target:set(sizes.target)
				end
			end
			else nil,
		value = draft,
		atoms = atoms,
		snap = if split then snap else nil,
		aside = function(): number?
			return Shared.pill_width_of("jump", name):get()
		end,
		on_pill_width = Shared.pill_teller("waiting", name),
		cargo = carried,
		on_remove_cargo = remove_carried,
		cargo_chip = Carried.chip_spec,
		drop_overlay = false,
		on_attach = if split
			then nil
			else function()
				ui.open_files({ title = ui.t("chat.composer.attach_files"):get(), multiple = true }):after(function(files: any)
					if files and #files > 0 then
						Shared.attach_files(files, chat)
						focus:add(1)
					end
				end, function() end)
			end,
		on_paste_image = if split
			then nil
			else function(): boolean
				store.paste_image():after(function(path: string?)
					if type(path) == "string" and path ~= "" then
						Shared.attach_pasted_image(path, chat)
						focus:add(1)
					end
				end, function() end)
				return true
			end,
		focus = if split then nil else focus,
		placeholder = function(): string
			local row = row_of(chat)
			return locale.s(if split then "chat.composer.placeholder" elseif row and kids.is_child_thread(row) then "chat.lane_tab.thread_placeholder" else "chat.lane_tab.placeholder")
		end,
		running = running,
		access = access,
		access_auto = function(): boolean
			return store.offers_auto(model:get())
		end,
		plan = plan,
		model = picker_model,
		effort = effort,
		fast = fast,
		options = options,
		open_model = open_model,
		send_with = function(): string
			return prefs.send_with:get()
		end,
		on_escape = function(): boolean
			return store.escape_chat(chat, running:peek())
		end,
		disabled = function(): boolean
			local s = session:get()
			return s ~= nil and (s.state == "missing" or s.state == "offline")
		end,
		mentions = if completions then completions.lists else nil,
		on_mention = if completions then completions.on_mention else nil,
		mention_empty = if completions then completions.empty else nil,
		mention_sections = if completions then completions.sections else nil,
		notice = ui.computed(function(): any
			local mine = notice:get()
			if mine then
				return mine
			end
			local link = machine.cloud_link(Draft.has_text(draft))
			return if link then LinkNotice.of { cloud = link } else nil
		end),
		on_dismiss_notice = function()
			notice:set(nil)
		end,
		on_notice_action = machine.wake,
		alerts = machine.alerts,
		on_alert_action = machine.on_alert,
		on_dismiss_alert = machine.dismiss,
		harnesses = function(): { any }
			return store.catalog:get().harnesses
		end,
		models_loading = function(): boolean
			return store.catalog:get().complete ~= true
		end,
		models = function(): { any }
			return store.catalog:get().models
		end,
		accounts = accounts.accounts,
		account_group = accounts.account_group,
		favorite_store = Favorites,
		on_account = accounts.on_account,
		on_accounts_open = accounts.on_accounts_open,
		usage = function(): any
			local s = session:get()
			if not s or (s.context_tokens == nil and s.context_window == nil) then
				return nil
			end
			return { tokens = s.context_tokens, window = s.context_window }
		end,
		project = project,
		projects = where.projects,
		device = device,
		model_device = store.model_device,
		hide_model_usage = true,
		devices = devices,
		checkout = checkout,
		branch = branch,
		branches = where.branches,
		branches_empty = where.branches_empty,
		branch_fixed = branch_fixed,
		on_new_project = function()
			local add: any = boundary.load("@app/screens/shell/add_project")
			if add then
				add.open()
			end
		end,
		on_send = on_send,
		on_stop = function()
			store.interrupt(chat)
		end,
		mention_enabled = if split and focused
			then function(_trigger: string): boolean
				return not focused()
			end
			elseif completions then completions.enabled
			else nil,
		question = asks.question,
		chosen = asks.chosen,
		on_pick = asks.on_pick,
		on_answer = asks.on_answer,
		on_close_question = asks.on_close_question,
		on_back = asks.on_back,
		approval = asks.approval,
		can_always = asks.can_always,
		on_approve = asks.on_approve,
		on_open_url = asks.on_open_url,
		on_cancel = asks.on_cancel,
		on_deny = asks.on_deny,
		queue = asks.queue,
		can_steer = function(): boolean
			local s = session:get()
			return running:get() and s ~= nil and s.steers == true
		end,
		turn_running = function(): boolean
			return running:get()
		end,
		on_queue_send = asks.on_queue_send,
		on_queue_edit = if split then nil else edits.on_queue_edit,
		on_queue_save = if split then nil else edits.on_queue_save,
		on_queue_cancel = if split then nil else edits.on_queue_cancel,
		on_queue_remove = asks.on_queue_remove,
		on_queue_reorder = asks.on_queue_reorder,
		todos = asks.todos,
		tasks = asks.tasks,
		on_stop_task = function(task: string)
			store.stop_task(chat, task):after(function() end, function()
				notice:set({ tone = "danger", text = locale.s("chat.composer.couldnt_stop_task"), dismissable = true })
			end)
		end,
		tray = tray,
	} }
end


function M.dock_height(slot: string): State<number>
	return ui.state(`chat_lane_dock_h_{slot}`, Dock.REST)
end

M.Tab = ui.component(function(props: { tab: any }): Node
	local tab = props.tab
	local slot, chat = tab.id, tab.chat
	local data = tab.data or {}
	local view = lanes.view(slot)
	local kind = ui.computed(function(): string
		return if lanes.unsent:get()[chat] then "unsent" else "chat"
	end)
	local focus = ui.use_state(0)
	local open_model = ui.use_state(0)
	local find = Find.bind(`chat.lane.{slot}.find`, view.messages, function(): boolean
		return true
	end, `lane-find-{slot}`)
	finders[slot], pickers[slot] = find, open_model
	focusers[slot] = if tab.kind == "side_chat" and data.split ~= true then focus else nil
	ui.on_cleanup(function()
		if finders[slot] == find then
			finders[slot], pickers[slot], focusers[slot] = nil, nil, nil
		end
	end)
	local context_project = ui.state(`chat_lane_project_{chat}`, nil :: string?)
	local context_device = ui.state(`chat_lane_device_{chat}`, nil :: string?)
	local lane_draft = ui.state(`chat_lane_draft_{chat}`, "")
	local lane_atoms = ui.state(`chat_lane_atoms_{chat}`, {} :: { ComposerAtoms.AtomEntry })
	local zone, carrying, carrying_session = nil :: any, nil :: any, nil :: any
	if tab.kind == "side_chat" and data.split ~= true then
		zone, carrying, carrying_session = Shared.own_drop_zone(`lane.{slot}`, chat, function()
			focus:add(1)
		end, { text = lane_draft, atoms = lane_atoms })
	end
	local split = data.split == true
	ui.effect(function()
		if kind:get() == "chat" and not split then
			lanes.watch(slot, chat, data.frozen == true, data.parent)
		end
	end)
	local offset = ui.state(if split then `chat_split_offset_{chat}` else `chat_lane_offset_{slot}`, T.PAST_END)
	local transcript_list = ui.ref()
	local anchor = ui.state(if split then `chat_split_anchor_{chat}` else `chat_lane_anchor_{slot}`, nil :: any)
	local function focused_now(): boolean
		local f = data.focused
		return f ~= nil and f() == true
	end
	local loaded = ui.computed(function(): boolean
		local s = view.session:get()
		return s ~= nil and s.id == chat and s.state ~= "loading"
	end)
	local messages: any = view.messages
	local reply: any = view.draft
	local function place_of(): any
		if Shared.shown:peek() == chat then
			return Shared.anchor:peek()
		end
		return Shared.places:peek()[chat]
	end
	local settled = false
	if split then
		ui.effect(function()
			local a = anchor:get()
			if not settled then
				return
			end
			local now = Shared.places:peek()
			if not same(now[chat], a) then
				local c = table.clone(now)
				c[chat] = a
				Shared.places:set(c)
			end
			if Shared.shown:peek() == chat and not same(Shared.anchor:peek(), a) then
				Shared.anchor:set(a)
			end
		end)
	end
	local ever = false
	local showable = ui.computed(function(): boolean
		if ever then
			return true
		end
		ever = messages:len() > 0 or loaded:get()
		return ever
	end)
	local dock_h = M.dock_height(slot)
	local dock_target = ui.state(`chat_lane_dock_target_{slot}`, Dock.REST)
	local room = Dock.room(function(): number
		return if split and focused_now() then Shared.dock_h:get() else dock_h:get()
	end, function(): number
		return if split and focused_now() then Shared.dock_target:get() else dock_target:get()
	end)
	local function lane_session(): any
		local s = view.session:get()
		return if s and s.state ~= "missing" then s else nil
	end
	local pictures = ReplyImages.for_session(lane_session)
	local sent_pictures = ReplyImages.for_attachments(function(): any
		local s = lane_session()
		if s then
			return { id = s.id, device = s.device, cwd = s.cwd, here = sessions.here:get() }
		end
		local ps = data.parent_session
		if type(ps) == "table" and type(ps.id) == "string" then
			return { id = ps.id, device = ps.device, cwd = ps.cwd, here = sessions.here:get() }
		end
		local parent = data.parent
		local open = store.session:get()
		if not parent or not open or open.id ~= parent or open.state == "missing" then
			return nil
		end
		return { id = open.id, device = open.device, cwd = open.cwd, here = sessions.here:get() }
	end)
	local function home_session(): string?
		if split then
			return chat
		end
		local s = route.session:peek()
		return if s then s.id else nil
	end
	local lane: LaneLinks.Lane = {
		kind = tab.kind,
		chat = chat,
		parent = data.parent,
		parent_session = data.parent_session,
		split = split,
		session = function(): any
			return view.session:peek()
		end,
	}
	local links = LaneLinks.view(lane, function(): { any }
		return view.messages:peek()
	end)
	local function attach_quote(q: any)
		if split then
			route.open_session(chat)
			ui.after(0, function()
				Shared.attach_quote(q, chat)
			end)
			return
		end
		Shared.attach_quote(q, chat)
		focus:add(1)
	end
	local function make_transcript(): Node
		return T.Transcript {
		on_branch = if tab.kind ~= "subagent" then function(m: any)
			if branching.offered(function(): any? return lane_session() or row_of(chat) end) then branching.branch(chat, m.id) end
		end else nil,
		branch_offered = function(): boolean
			return branching.offered(function(): any? return lane_session() or row_of(chat) end)
		end,
		branch_locked = function(): string?
			return branching.locked(function(): any? return lane_session() or row_of(chat) end)
		end,
		ref = transcript_list,
		name = `lane.{slot}`,
		quote_key = chat,
		-- Files named in a reply show as cards, as in the main chat (screens/chat/file_cards).
		file_cards = FileCards(function(): any?
			local s = view.session:peek()
			return if s and s.state ~= "missing" then s else nil
		end),
		file_link = function(target: string): boolean
			local s = view.session:peek()
			return FileLinks.resolve(target, if s and s.state ~= "missing" then s.cwd else nil) ~= nil
		end,
		measure = function(): number
			return prefs.conversation_width:get() + (if split then 24 else 0)
		end,
		side = if split then 20 else nil,
		fade_lead = if split then 12 else nil,
		messages = messages,
		draft = reply,
		offset = offset,
		keep = anchor,
		foot = if tab.kind == "subagent" then nil else room.foot,
		foot_target = if tab.kind == "subagent" then nil else room.foot_target,
		beside = if tab.kind == "subagent"
			then nil
			else function(): number?
				return Shared.pill_width_of("waiting", if split and focused_now() then "window" else `lane.{slot}`):get()
			end,
		on_jump_width = Shared.pill_teller("jump", `lane.{slot}`),
		compact = function(): boolean
			return prefs.compact_transcript:get()
		end,
		can_ask_side = function(): boolean
			return lanes.takes_side(chat)
		end,
		on_side_chat = if tab.kind ~= "subagent" then function(q: any)
			QuoteSide.ask(chat, home_session(), q)
		end else nil,
		can_add_to_chat = function(): boolean
			return not thread(tab) and lanes.side_owner(chat) ~= chat
		end,
		on_add_to_chat = if tab.kind == "side_chat" and not split then function(m: any)
			local parent = lanes.side_owner(chat)
			if parent == chat then return end
			local row = row_of(chat)
			Shared.attach_quote({ text = m.copy, who = (if row then row.harness_name else nil) or "Side chat", from = M.title(tab) }, parent)
			ui.shared("panel.full_focus", "side"):set("main")
			Shared.focus:add(1)
		end else nil,
		on_attach = if tab.kind == "subagent" then nil else attach_quote,
		find = if split then nil else find.marks(),
		turn_state = if tab.kind == "subagent" then nil else TurnGlue.of(function(): any
			return view.session:get()
		end),
		on_retry = function(message: string)
			store.retry(chat, message)
		end,
		on_jump = if split
			then function()
				ui.after(0, function()
					Shared.focus:add(1)
				end)
			end
			else nil,
		pictures = pictures,
		sent_pictures = sent_pictures,
		on_open_subagent = function(sub: any)
			local home = home_session()
			if home then
				lanes.open_subagent(home, sub, (LaneLinks.owner(lane)))
			end
		end,
		open_link = links.open,
		open_path = links.open_path,
		path_menu = links.path_menu,
		path_tip = links.path_tip,
		link_owner = links.web_owner,
		chat_of = Shared.chat_of,
		open_sender = function(chat: string, title: string)
			local home = home_session()
			if chat == home then
				links.open(`zeron-chat:{chat}`)
			elseif home then
				lanes.open(home, { kind = "side_chat", id = chat, title = title })
			end
		end,
		link_menu = links.link_menu,
		link_chip = links.link_chip,
		link_code = links.code,
		link_busy = links.busy,
		link_reply = links.of_reply,
		was_at_end = if split then anchor:peek() == nil else nil,
	}
	end
	local transcript = if split
		then ui.presence(function(): string
			return if showable:get() then "shown" else "waiting"
		end, function(k: string): Node
			if k == "waiting" then
				return ui.div {}
			end
			ui.batch(function()
				offset:set(T.PAST_END)
				anchor:set(place_of())
			end)
			settled = false
			ui.after(400, function()
				settled = true
			end)
			return make_transcript()
		end, { w_full = true, grow = 1, min_h = 0 })
		else make_transcript()
	if tab.kind == "subagent" then
		return ui.column { id = `lane-{slot}`, class = "lane-tab subagent-tab", provide = { session = chat }, grow = 1, w_full = true, min_h = 0, relative = true, transcript, find.Bar() }
	end
	return ui.column {
		id = `lane-{slot}`,
		class = "lane-tab side-chat-tab",
		provide = { session = chat },
		grow = 1,
		w_full = true,
		min_h = 0,
		ui.presence(function(): string
			return "chat"
		end, function(k: string): Node
			local body: { [any]: any } = {
				grow = 1,
				w_full = true,
				min_h = 0,
				relative = true,
				ui.column {
					w_full = true,
					h_full = true,
					min_h = 0,
					pb = Dock.page_pad(),
					ui.column {
						w_full = true,
						grow = 1,
						min_h = 0,
						relative = true,
						ui.show(function(): boolean return lanes.unsent:get()[chat] ~= nil end, ui.text {
							class = "lane-context",
							text_size = "$font.size.sm",
							color = "$text.secondary",
							p = "$space.3",
							function(): string
								local project = context_project:get()
								local device = context_device:get()
								local reason = lanes.blank_reason(chat, project, device)
								if reason then return locale.s(`chat.lane_tab.blank_{reason}`) end
								local source = lanes.side_source(chat)
								local now = sessions.now:get()
								local title = source
								for _, list in { now.chats, now.archived or {} } do
									for _, c in list do if c.id == source then title = c.title end end
								end
								for _, list in now.children or {} do
									for _, c in list do if c.id == source then title = c.title end end
								end
								return locale.s("chat.lane_tab.knows", { title = title })
							end,
						}),
						transcript,
						MessageRail.MessageRail {
							messages = messages,
							list = transcript_list,
							offset = offset,
							draft = reply,
							foot = room.foot,
							gate = true,
							name = `lane.{slot}`,
							refocus = function()
								if split then
									Shared.focus:add(1)
								else
									focus:add(1)
								end
							end,
						},
						if split then nil else find.Bar(),
					},
				},
				ui.div {
					absolute = true,
					left = 0,
					right = 0,
					top = 0,
					bottom = 0,
					pointer_events = "none",
					opacity = function(): number
						return if split and focused_now() then 0 else 1
					end,
					hidden = function(): boolean
						return split and focused_now()
					end,
					Dock.Dock { height = dock_h, composer = composer(chat, view, `lane.{slot}`, focus, open_model, data.split == true, if split then focused_now else nil, lane_draft, lane_atoms, dock_target, home_session), id = `lane-composer-{slot}` },
				},
			}
			if zone then
				for k, v in zone do
					body[k] = v
				end
				table.insert(body, DropOverlay { shown = carrying, id = `lane-drop-{slot}` })
				table.insert(body, DropOverlay { shown = carrying_session, id = `lane-drop-mention-{slot}`, label = ui.t("chat.composer.drop_to_mention") :: any })
				body.on_key = function(e: any): boolean
					if e.key == "Escape" and not e.shift and not e.cmd and not e.alt then
						local s = view.session:peek()
						return store.escape_chat(chat, s ~= nil and s.running == true)
					end
					return false
				end
			end
			return ui.column(body :: any)
		end, { grow = 1, w_full = true, min_h = 0 }),
	}
end)

return M
