--!strict

local ds = require("@ds")
local locale = require("@ds/locale")
local SessionLanes = require("@ds/session_lanes")
local sessions = require("@account/sessions")
local kids = require("@app/screens/shell/kids")
local route = require("@app/screens/shell/route")
local store = require("@app/screens/chat/store")
local Where = require("@app/screens/chat/where")

local M = {}

M.visible = ui.persist("chat_lanes_shown", false)

M.enabled = ui.state("chat_lanes_enabled", false)

function M.on(): boolean
	return M.enabled:get()
end

function M.shown(): boolean
	return M.enabled:get() and M.visible:get()
end

function M.toggle()
	M.visible:set(not M.visible:peek())
end

local function row(): sessions.Chat?
	local s = route.session:get()
	if not s then
		return nil
	end
	for _, c in sessions.now:get().chats do
		if c.id == s.id then
			return c
		end
	end
	return nil
end

function M.badge(): number
	local c = row()
	if not c then
		return 0
	end
	return (c.running_subagents or 0) + (c.working_side_chats or 0) + (c.working_child_threads or 0)
end

function M.side(id: string?): { sessions.Child }
	local out = {}
	for _, c in sessions.children(id) do
		if not kids.is_child_thread(c) then
			table.insert(out, c)
		end
	end
	return out
end

function M.child_threads(id: string?): { sessions.Child }
	local out = {}
	for _, c in sessions.children(id) do
		if kids.is_child_thread(c) then
			table.insert(out, c)
		end
	end
	return out
end

function M.subagents_of(messages: { any }): { any }
	local out, seen = {}, {}
	local function walk(tools: { any }?, at: number?)
		for _, t in tools or {} do
			local sub = t.subagent
			if sub and sub.ref and not seen[sub.ref] then
				seen[sub.ref] = true
				table.insert(out, { ref = sub.ref, title = sub.title or locale.s("chat.lanes.subagent"), status = sub.status, at = at })
			end
		end
	end
	local function blocks(list: { any }?, at: number?)
		for _, b in list or {} do
			walk(b.tools, at)
			blocks(b.blocks, at)
		end
	end
	for _, m in messages do
		walk(m.tools, m.started)
		blocks(m.blocks, m.started)
	end
	return out
end

local published = ui.shared("chat.subagents", {} :: { any })
local subagents = ui.computed(function(): { any }
	local out: { any } = {}
	for _, s in published:get() do
		table.insert(out, { ref = s.ref, title = s.title or locale.s("chat.lanes.subagent"), status = s.status, at = s.at })
	end
	return out
end)

function M.subagents(): { any }
	return subagents:get()
end

local CHILD = "chat:"

local asks = ui.shared("chat.asks", {} :: { [string]: string })
local ask_details = ui.shared("chat.ask_details", {} :: { [string]: any })
local OPTION = "option:"
local function ask_of(child: string): any
	local kind = asks:get()[child]
	local ask = ask_details:get()[child]
	if not kind or not ask then
		return nil
	end
	if ask.kind == "approval" then
		return {
			id = ask.request,
			code = ask.command,
			words = ask.detail,
			answers = {
				{ id = "deny", label = locale.s("chat.delegates.deny") },
				{ id = "once", label = locale.s("chat.delegates.allow"), primary = true },
			},
		}
	end
	local answers = {}
	for _, option in ask.options or {} do
		table.insert(answers, { id = OPTION .. option, label = option })
	end
	local picks = #answers > 0
	table.insert(answers, { id = "open", label = locale.s(if picks then "chat.delegates.other" else "chat.delegates.answer"), primary = not picks })
	return { id = ask.request, words = ask.detail, options = picks, answers = answers }
end
function M.tasks(session: string?): { any }
	local asking, active, finished = {}, {}, {}
	for _, s in subagents:get() do
		local task = { id = s.ref, kind = "agent", name = s.title }
		if s.status == "done" or s.status == "failed" then
			task.ended = s.status
			task.failed = s.status == "failed" or nil
			table.insert(finished, 1, task)
		else
			table.insert(active, task)
		end
	end
	local children = table.clone(sessions.children(session))
	table.sort(children, function(a: any, b: any): boolean
		return (a.created or 0) < (b.created or 0)
	end)
	for _, c in children do
		if kids.is_child_thread(c) then
			local task: any = {
				id = CHILD .. c.id,
				thread = true,
				kind = "agent",
				name = kids.title(c),
				detail = sessions.ran_on(c),
			}
			local st = c.status
			if st == "working" or st == "waiting" or st == "input" then
				task.since = c.since
				task.stops = true
				if st == "input" then
					task.state = if asks:get()[c.id] == "approval" then "approval" else "input"
					task.ask = ask_of(c.id)
				elseif st == "waiting" then
					task.state = "waiting"
				end
				table.insert(if task.state == "approval" or task.state == "input" then asking else active, task)
			else
				task.ended = if st == "failed" then "failed" else "done"
				task.failed = st == "failed" or nil
				table.insert(finished, 1, task)
			end
		end
	end
	table.move(active, 1, #active, #asking + 1, asking)
	table.move(finished, 1, #finished, #asking + 1, asking)
	return asking
end

function M.open_task(session: string, ref: string)
	if string.sub(ref, 1, #CHILD) == CHILD then
		local id = string.sub(ref, #CHILD + 1)
		for _, c in sessions.children(session) do
			if c.id == id then
				M.open(session, { kind = "side_chat", id = c.id, title = c.title })
				return
			end
		end
		return
	end
	for _, s in subagents:peek() do
		if s.ref == ref then
			M.open_subagent(session, s)
			return
		end
	end
end

function M.child_of(ref: string): string?
	return if string.sub(ref, 1, #CHILD) == CHILD then string.sub(ref, #CHILD + 1) else nil
end

function M.answer_task(session: string, ref: string, answer: string, failed: () -> ())
	local child = M.child_of(ref)
	if answer == "open" then
		M.open_task(session, ref)
	elseif child then
		local ask = ask_details:peek()[child]
		local option = if string.sub(answer, 1, #OPTION) == OPTION then string.sub(answer, #OPTION + 1) else nil
		store.respond_child(child, if ask then ask.request else "", if option then "option" else answer, option):after(function() end, failed)
	end
end

local closed_slots: { [string]: boolean } = {}
local views: { [string]: any } = {}
function M.view(slot: string): any
	if not views[slot] then
		local view = {
			session = ui.shared(`chat.lane.{slot}.session`, nil :: any),
			messages = ui.shared(`chat.lane.{slot}.messages`, {} :: { any }),
			draft = ui.shared(`chat.lane.{slot}.draft`, { id = "", text = "" } :: any),
		}
		if closed_slots[slot] then return view end
		views[slot] = view
	end
	return views[slot]
end

function M.session_of(id: string): any
	local open = store.session:get()
	if open and open.id == id then return open end
	for _, view in views do
		local session = view.session:get()
		if session and session.id == id then return session end
	end
	return nil
end

function M.watch(slot: string, id: string?, frozen: boolean?, chat: string?)
	if id and closed_slots[slot] then return end
	ui.invoke("chat.open_lane", {
		slot = slot,
		id = if id then id else ui.null,
		frozen = frozen == true,
		chat = if chat then chat else ui.null,
	})
end

function M.close(slot: string)
	if closed_slots[slot] then return end
	closed_slots[slot] = true
	views[slot] = nil
	M.watch(slot, nil)
end

function M.new_id(): string
	local function hex(n: number): string
		local out = {}
		for _ = 1, n do
			table.insert(out, string.format("%x", math.random(0, 15)))
		end
		return table.concat(out)
	end
	return `{hex(8)}-{hex(4)}-4{hex(3)}-{string.format("%x", math.random(8, 11))}{hex(3)}-{hex(12)}`
end

M.opener = nil :: ((session: string, lane: { kind: string, id: string, title: string, data: any? }) -> ())?

function M.open(session: string, lane: { kind: string, id: string, title: string, data: any? })
	ui.shared("panel.full_focus", "side"):set("side")
	local opener = M.opener
	if opener then
		opener(session, lane)
	end
end

function M.open_subagent(session: string, sub: any, owner: { id: string, cwd: string?, device: string? }?)
	local frozen = sub.status == "done" or sub.status == "failed"
	local parent: { id: string, cwd: string?, device: string? }? = nil
	if owner and type(owner.id) == "string" and owner.id ~= "" and owner.id ~= session then
		parent = { id = owner.id, cwd = owner.cwd, device = owner.device }
	end
	M.open(session, {
		kind = "subagent",
		id = sub.ref,
		title = sub.title or locale.s("chat.lanes.subagent"),
		data = { frozen = frozen, parent = if parent then parent.id else session, parent_session = parent },
	})
end

M.unsent = ui.state("chat_lanes_unsent", {} :: { [string]: string })
M.sources = ui.state("chat_lanes_sources", {} :: { [string]: string })
M.handoff = ui.state("chat_lanes_handoff", {} :: { [string]: any })
M.take_keys = ui.state("chat_lanes_take_keys", {} :: { [string]: boolean })
M.starts = ui.state("chat_lanes_starts", {} :: { [string]: { project: string?, device: string? } })
local owners = ui.state("chat_lanes_owners", {} :: { [string]: string })
local attempts = ui.state("chat_lanes_attempts", {} :: { [string]: any })
local sending: { [string]: boolean } = {}

local function set_in(s: State<any>, key: string, value: any)
	local now = table.clone(s:peek())
	now[key] = value
	s:set(now)
end

local function chat_row(id: string?): any
	local now = sessions.now:get()
	for _, list in { now.chats, now.archived or {} } do
		for _, c in list do
			if c.id == id then return c end
		end
	end
	for _, list in now.children or {} do
		for _, c in list do
			if c.id == id then return c end
		end
	end
	return nil
end

function M.takes_side(chat: string?): boolean
	local row = chat_row(chat)
	local open = store.session:get()
	return chat ~= nil and (if row then not kids.is_child_thread(row) else M.unsent:get()[chat] ~= nil or (open ~= nil and open.id == chat))
end

function M.side_source(chat: string): string
	return M.sources:get()[chat] or M.unsent:get()[chat] or chat
end

function M.side_owner(chat: string): string
	local row = chat_row(chat)
	return (if row then row.parent else nil) or M.unsent:get()[chat] or chat
end

local function blank_reason(source: any, project: string?, device: string?): string?
	if not source then return nil end
	if device ~= source.device then return "device" end
	if (if project == "none" then nil else project) ~= source.project then return "project" end
	return nil
end

function M.blank_reason(id: string, project: string?, device: string?): string?
	local source = M.side_source(id)
	return blank_reason(chat_row(source) or M.session_of(source), project, device)
end

function M.new_side_chat(session: string?, at: { project: string?, device: string? }?, from: { source: string?, handoff: { text: string, atoms: any?, quotes: any?, cargo: { any }?, send: boolean }? }?): string?
	if not session then
		ds.toast.show { title = locale.s("chat.lanes.need_conversation"), tone = "warning" }
		return nil
	end
	local source = if from and from.source then from.source else session
	if not M.takes_side(source) then return nil end
	local id = M.new_id()
	if at and (at.project or at.device) then
		set_in(M.starts, id, { project = at.project, device = at.device })
	end
	set_in(M.unsent, id, M.side_owner(source))
	set_in(M.sources, id, M.side_source(source))
	local known = chat_row(M.side_source(source))
	if known then set_in(owners, id, known.parent or known.id) end
	if from and from.handoff then
		local handoff = table.clone(from.handoff)
		handoff.cargo = {}
		local origin = known or M.session_of(M.side_source(source))
		for _, item in from.handoff.cargo or {} do
			local carried = table.clone(item)
			if carried.on_host then carried.device = carried.device or (if origin then origin.device else nil) end
			table.insert(handoff.cargo, carried)
		end
		set_in(M.handoff, id, handoff)
	end
	set_in(M.take_keys, id, true)
	M.open(session, { kind = "side_chat", id = id, title = locale.s("chat.lanes.new_side_chat") })
	return id
end

-- Show host-file warnings against the current child host. Dispatch also
-- checks that it still matches the accepted first-send destination.
function M.first_device(id: string, place: { [string]: any }?): string?
	local child = chat_row(id) or M.session_of(id)
	if child and child.device then return child.device end
	local attempt = attempts:get()[id]
	if attempt then return attempt.device end
	if place then return place.device end
	local source = M.side_source(id)
	local origin = chat_row(source) or M.session_of(source)
	return if origin then origin.device else nil
end

function M.send_first(id: string, text: string, picks: { [string]: any }?, place: { [string]: any }?, slot: string?, freeze: (() -> ())?): any
	local parent = M.unsent:peek()[id]
	local result = { ok = nil :: boolean?, err = nil :: any, waiting = {} :: { any } }
	local promise = {
		after = function(_self: any, done: (any) -> (), failed: ((any) -> ())?)
			if result.ok == true then
				done(nil)
			elseif result.ok == false then
				if failed then
					failed(result.err)
				end
			else
				table.insert(result.waiting, { done = done, failed = failed })
			end
		end,
	}
	local function settle(ok: boolean, err: any)
		sending[id] = nil
		result.ok, result.err = ok, err
		for _, w in result.waiting do
			if ok then
				w.done(nil)
			elseif w.failed then
				w.failed(err)
			end
		end
	end
	if sending[id] then
		-- A second submit must not start another create or dispatch.
		result.ok, result.err = false, { message = locale.s("chat.lanes.couldnt_create"), phase = "create" }
		return promise
	end
	sending[id] = true
	local source = M.sources:peek()[id] or parent
	local function selection(): any
		if not parent or not source then return nil end
		local row = chat_row(source)
		local origin = row or M.session_of(source)
		local owner = if row then row.parent or row.id else owners:peek()[id]
		if not origin or not origin.device or not owner then return nil end
		local target = place or origin
		return {
			source = source, parent = owner,
			history = place == nil or blank_reason(origin, place.project, place.device) == nil,
			project = if target.project == "none" then nil else target.project,
			device = target.device, branch = if place then place.branch else nil, cwd = if place then place.cwd else nil,
			worktree = target.worktree == true,
		}
	end
	local function same(a: any, b: any): boolean
		if not a or not b then return false end
		for _, key in { "source", "parent", "history", "project", "device", "branch", "cwd", "worktree" } do
			if a[key] ~= b[key] then return false end
		end
		return true
	end
	local function files_ok(): boolean
		local device = M.first_device(id, place)
		for _, item in (if picks then picks.attachments else nil) or {} do
			if item.on_host and item.path and (not item.device or item.device ~= device) then
				settle(false, { message = `{item.name or item.path} · {locale.s("panel.host_file.other_device")}`, phase = "create" })
				return false
			end
		end
		return true
	end
	local target = selection()
	if not target then
		settle(false, { phase = "create" })
		return promise
	end
	-- The fork can be durable before its reply or registry row arrives. Only
	-- retry this id with the same history choice and destination.
	local prior = attempts:peek()[id]
	if prior and not same(prior, target) then
		settle(false, { message = "side_destination_locked", phase = "create" })
		return promise
	end
	if not files_ok() then return promise end
	if not prior and freeze then freeze() end
	target.created = prior ~= nil and prior.created == true
	set_in(attempts, id, target)
	set_in(M.unsent, id, target.parent)
	local function dispatch()
		if not files_ok() then return end
		local child = chat_row(id)
		if child and (child.device ~= target.device or child.project ~= target.project
			or child.parent ~= target.parent or child.child_kind == "subagent"
			or (target.branch ~= nil and child.branch ~= target.branch)
			or (target.cwd ~= nil and child.cwd ~= target.cwd)) then
			settle(false, { message = "history_conflict", phase = "create" })
			return
		end
		-- A submitted send survives closing its tab, but its delayed create
		-- must not reopen the closed slot and leave its watches subscribed.
		if slot and not closed_slots[slot] then
			local panels = require("@app/screens/panel/state").sessions:peek()
			for _, panel in panels do
				for _, tab in panel.tabs do
					if tab.id == slot and tab.chat == id then M.watch(slot, id) end
				end
			end
		end
		-- The create call validates the synced destination before resolving.
		-- Keep its chosen setup through dispatch and revalidate it on retries.
		local req: { [string]: any } = if picks then table.clone(picks) else {}
		if req._inherit_access then
			-- If the source is no longer open, keep the child's authoritative
			-- inherited config instead of sending a cached display permission.
			local origin = M.session_of(target.source)
			req.access = if origin and origin.configured == true then origin.access else nil
		end
		req._inherit_access = nil
		req.session, req.text, req.fresh = id, text, true
		req._side_destination = { device = target.device, project = target.project, parent = target.parent,
			branch = target.branch, cwd = target.cwd }
		req.project, req.branch, req.cwd = target.project, target.branch, target.cwd
		req.worktree = target.worktree or nil
		store.send(req :: any):after(function()
			set_in(attempts, id, nil)
			set_in(M.unsent, id, nil)
			Where.release(`lane.{id}`)
			set_in(M.sources, id, nil)
			set_in(owners, id, nil)
			set_in(M.starts, id, nil)
			settle(true, nil)
		end, function(err: any)
			settle(false, err)
		end)
	end
	if target.created then dispatch(); return promise end
	local creating = if target.history
		then sessions.create_from_history {
			id = id, source = source, parent = target.parent, mode = "side", device = target.device,
			branch = if place then place.branch else nil, cwd = if place then place.cwd else nil,
		}
		else sessions.create {
			id = id, source = source, parent = target.parent, device = target.device, project = target.project,
			no_project = target.project == nil or nil, branch = target.branch, cwd = target.cwd,
		}
	creating:after(function()
		local made = table.clone(target)
		made.created = true
		set_in(attempts, id, made)
		dispatch()
	end, function(err: any)
		local message = if type(err) == "table" or type(err) == "userdata" then err.message elseif type(err) == "string" then err else nil
		-- These exact sessions action errors are preflight failures, before
		-- a create is issued. Timeout, sync failure and disconnect are not.
		local not_started = message == "offline" or message == "missing"
			or message == "The source chat’s computer is not known yet. Try again once it has loaded."
		-- A failed retry cannot rule out a commit from an earlier attempt.
		if not_started and not prior and not chat_row(id) and not M.session_of(id) then
			set_in(attempts, id, nil)
			Where.release(`lane.{id}`)
		end
		settle(false, { message = message, phase = "create" })
	end)
	return promise
end

function M.Card(): Node
	local function session(): string?
		local s = route.session:get()
		return if s then s.id else nil
	end
	return SessionLanes {
		session = session,
		side = function(): { any }
			return M.side(session())
		end,
		child_threads = function(): { any }
			return M.child_threads(session())
		end,
		subagents = function(): { any }
			local s = store.session:get()
			return if s and s.id == session() then M.subagents() else {}
		end,
		can_new = function(): boolean
			local s = session()
			return s == nil or M.takes_side(s)
		end,
		on_new = function()
			M.new_side_chat(session())
		end,
		on_open_side = function(child: any)
			local s = session()
			if s then
				M.open(s, { kind = "side_chat", id = child.id, title = child.title })
			end
		end,
		on_open_child_thread = function(child: any)
			local s = session()
			if s then
				M.open(s, { kind = "side_chat", id = child.id, title = child.title })
			end
		end,
		on_open_subagent = function(sub: any)
			local s = session()
			if s then
				M.open_subagent(s, sub)
			end
		end,
	}
end

function M.Overlay(): Node
	return ui.show(M.shown, ui.column {
		absolute = true,
		top = ui.raw(12, "the card's inset from the page's corner"),
		right = ui.raw(12, "the card's inset from the page's corner"),
		M.Card(),
	})
end

return M
