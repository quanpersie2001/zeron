-- Full workspace-rail Transcript; only the native selection boundary is faked.
ui.theme.strict("warn")
require("@ds/tokens").setup()
require("./cloud_stub")
local Selection = require("@ds/selection_menu")
local payload = nil :: any
local reads = ui.state("workspace_selection_reads", 0)
Selection.read = function() reads:add(1); return payload end
Selection.clear = function() payload = nil end
local Inline = require("@ds/inline_quotes")
local mounted = {} :: { any }
local quotes: any = nil
local new = Inline.new
Inline.new = function(...: any): any
	local own = new(...)
	quotes = own
	local register = own.register
	own.register = function(...: any): any
		local node = register(...)
		table.insert(mounted, { node = node, own = own })
		ui.on_cleanup(function()
			for i, entry in mounted do
				if entry.node == node then table.remove(mounted, i); break end
			end
		end)
		return node
	end
	return own
end
local Transcript = require("@ds/transcript").Transcript
local Shared = require("@app/screens/chat/shared")
local Quote = require("@ds/quote")
local Side = require("@app/screens/chat/quote_side")
local lanes = require("@app/screens/chat/lanes")
local panel = require("@app/screens/panel/state")
local sessions = require("@account/sessions")
local TEXT = "repeat café repeat"
local KEY = "selection-source"
sessions.now:set_key("chats", { { id = KEY }, { id = "selection-owner" } })
local report = ui.state("workspace_selection_report", {} :: any)
local side_result = ui.state("workspace_selection_side", false)
local messages = ui.state("workspace_selection_messages", {
	{ id = "selection-message", role = "assistant", text = TEXT, model = "Fixture Agent", at = "Today" },
} :: { any })
local function command(id: string, run: () -> ())
	ui.command { id = `selection.{id}`, title = id, run = run }
end
local function inspect()
	local cargo = Shared.cargo_of(KEY)
	local marks, pending = 0, 0
	for _, entry in mounted do
		for _, mark in entry.own.marks(entry.node) do
			marks += 1
			if #cargo == 0 then pending += 1 end
		end
	end
	local quotes = {}
	for _, item in cargo do table.insert(quotes, Quote.of_chip(item)) end
	report:set({ cargo = cargo, marks = marks, pending = pending, sent = Quote.with_quotes("Question", quotes) })
end
command("inspect", inspect)
local function select(legacy: boolean)
	if quotes.select({ "selection-message" }) then
		ui.after(0, function() select(legacy) end)
		return
	end
	for _, entry in mounted do
		local node = entry.node
		if node.text == TEXT then
			local el = assert(node.ref:peek(), "mounted transcript text")
			local rect = { x = el.x, y = el.y, w = el.width, h = math.min(el.height, 24) }
			payload = { text = "repeat", top = rect, bottom = rect }
			if not legacy then
				payload.segments = {{ node_text = TEXT, start_byte = 13, end_byte = 19, rects = { rect } }}
			end
			return
		end
	end
	error("expected registered transcript text")
end
command("new", function() select(false) end)
command("legacy", function() select(true) end)
command("remove", function()
	local cargo = Shared.cargo_of(KEY)
	assert(#cargo == 1, "one quote before removal")
	Shared.remove_cargo_of(KEY, cargo[1].id)
end)

-- Use real unsent lanes/open, replacing only remote session creation and panel hosting.
local creates, opens = {}, {}
sessions.create_from_history = function(req: any): any
	table.insert(creates, req)
	return { after = function() error("selection must not create a chat") end }
end
sessions.create = sessions.create_from_history
lanes.opener = function(owner: string, lane: any)
	table.insert(opens, { owner = owner, id = lane.id })
	local key = panel.key(owner, nil)
	for _, tab in panel.of(key).tabs do
		if tab.chat == lane.id then panel.activate(key, tab.id); return end
	end
	panel.open(key, "side_chat", { chat = lane.id, title = lane.title, data = lane.data })
end
command("side", function()
	local now = table.clone(sessions.now:peek())
	now.chats = { { id = KEY }, { id = "selection-owner" }, { id = "unrelated" } }
	now.children = { [KEY] = {
		{ id = "side-a", parent = KEY, child_kind = "side" },
		{ id = "side-b", parent = KEY },
	} }
	sessions.now:set(now)
	local source = { id = "source", kind = "side_chat", chat = KEY }
	local a = { id = "a", kind = "side_chat", chat = "side-a" }
	local b = { id = "b", kind = "side_chat", chat = "side-b" }
	local file = { id = "file", kind = "file" }
	local state = { tabs = { source, a, b, file }, active = "b", visited = { "a", "b" } }
	assert(Side.target(state, KEY) == b, "active side chat wins")
	state.active = "file"
	assert(Side.target(state, KEY) == a, "visited is MRU-first")
	state.visited = { "source", "missing" }
	assert(Side.target(state, KEY) == b, "fallback is newest eligible tab")
	assert(Side.target({ tabs = { source, file }, active = "source", visited = { "source" } }, KEY) == nil, "never target source or file")
	local unrelated = { id = "unrelated", kind = "side_chat", chat = "unrelated" }
	assert(Side.target({ tabs = { unrelated, a }, active = "unrelated", visited = {} }, KEY) == a, "a top-level sender tab is not a side target")
	assert(Side.target({ tabs = { { id = "missing", kind = "side_chat", chat = "missing" } }, active = "missing", visited = {} }, KEY) == nil, "unknown restored roles are not side targets")
	now = table.clone(sessions.now:peek())
	now.children = { owner = { { id = "child", parent = "owner", child_kind = "subagent" } } }
	sessions.now:set(now)
	assert(Side.target({ tabs = { { id = "child-tab", kind = "side_chat", chat = "child" } }, active = "child-tab", visited = {} }, KEY) == nil, "child threads are not side targets")
	panel.open(panel.key("selection-owner", nil), "side_chat", { chat = "child", title = "Child thread" })
	local q = { text = "repeat", who = "Fixture Agent", msg_id = "selection-message", note = "side note" }
	local full_focus = ui.shared("panel.full_focus", "side")
	full_focus:set("main")
	local id = assert(Side.ask(KEY, "selection-owner", q))
	assert(full_focus:peek() == "side", "asking reveals side rather than leaving main full-focus")
	assert(#creates == 0 and id ~= "child" and lanes.unsent:peek()[id] == KEY, "selection opens an unsent side tab rather than a child thread")
	assert(lanes.sources:peek()[id] == KEY, "source is distinct from panel owner")
	assert(#opens == 1 and opens[1].owner == "selection-owner" and opens[1].id == id, "owner panel opens")
	assert(#Shared.cargo_of(KEY) == 0 and #Shared.cargo_of(id) == 1, "keyed target cargo, not source cargo")
	assert(Shared.cargo_of(id)[1].note == "side note" and Side.focus(id):peek() == 1, "note and focus follow target")
	local chip = Shared.cargo_of(id)[1].id
	q.note = "updated side note"
	full_focus:set("main")
	assert(Side.ask(KEY, "selection-owner", q) == id, "reuse owner's existing side chat")
	assert(full_focus:peek() == "side", "reuse also resets full-focus to side")
	assert(#creates == 0 and #opens == 2, "reuse reveals without creating")
	assert(#Shared.cargo_of(id) == 1 and Shared.cargo_of(id)[1].id == chip, "deduplicate quote, preserve chip identity")
	assert(Shared.cargo_of(id)[1].note == "updated side note" and Side.focus(id):peek() == 2, "reuse updates note and requests focus")
	assert(#Shared.cargo_of("selection-owner") == 0, "owner is not cargo destination")
	side_result:set(true)
end)

local identity_result = ui.state("workspace_selection_identity", false)
command("identity", function()
	local first = { msg_id = "one", node_text = "same", node_key = "block-a", key_occurrence = 1, occurrence = 1, start_byte = 0, end_byte = 4 }
	local last = { msg_id = "two", node_text = "same", node_key = "block-b", key_occurrence = 2, occurrence = 2, start_byte = 0, end_byte = 4 }
	local q = { text = "same same", who = "Several messages", msg_id = "one", byte_range = first, segments = { first, last } }
	local function copy(): any
		local out = table.clone(q)
		out.byte_range = table.clone(first)
		out.segments = { table.clone(first), table.clone(last) }
		return out
	end
	assert(Quote.same(q, copy()), "copied multi-segment identity matches")
	local streamed = copy()
	for _, segment in streamed.segments do segment.node_text ..= " appended suffix" end
	streamed.byte_range.node_text ..= " appended suffix"
	assert(Quote.same(q, streamed) and Quote.same(streamed, q), "streamed suffix preserves stable keyed range identity in either direction")
	local changed_prefix = copy()
	changed_prefix.segments[2].node_text = "else appended suffix"
	assert(not Quote.same(q, changed_prefix), "streamed node must retain the prefix through the selected end byte")
	local unkeyed = copy()
	unkeyed.segments[2].node_key = nil
	assert(not Quote.same(unkeyed, streamed), "suffix tolerance requires a stable node key")
	local moved_range = copy()
	moved_range.segments[2].end_byte = 3
	assert(not Quote.same(moved_range, streamed), "streamed suffix does not excuse changed byte range")
	for field, value in { msg_id = "different", node_text = "else", node_key = "block-c", key_occurrence = 3, occurrence = 3, start_byte = 1, end_byte = 3 } do
		local other = copy()
		other.segments[2][field] = value
		assert(not Quote.same(q, other), `second segment {field} distinguishes quote despite identical text and first byte range`)
	end
	local shorter = copy()
	table.remove(shorter.segments)
	assert(not Quote.same(q, shorter), "segment count is identity")
	local reversed = copy()
	reversed.segments = { reversed.segments[2], reversed.segments[1] }
	assert(not Quote.same(q, reversed), "segment order is identity")
	local key = "selection-multi-identity"
	local one = Shared.attach_quote(q, key)
	local same = copy()
	same.note = "reselected"
	local updated = Shared.attach_quote(same, key)
	assert(updated.id == one.id and #Shared.cargo_of(key) == 1, "same multi-segment quote updates in place")
	local other = copy()
	other.segments[2].node_key = "block-c"
	local two = Shared.attach_quote(other, key)
	assert(two.id ~= one.id and #Shared.cargo_of(key) == 2, "different second segment creates separate cargo")
	assert(Shared.cargo_of(key)[1].note == "reselected", "distinct quote does not overwrite original note")
	local quote1 = { id = "quote-1", kind = "annotation", quote = "same", index = 1 }
	local quote3 = { id = "quote-3", kind = "annotation", quote = "same", index = 3 }
	local browser1 = { id = "browser-1", kind = "annotation", element = "button", index = 9, annotation = { index = 9 } }
	local browser2 = { id = "browser-2", kind = "annotation", element = "link", index = 8, annotation = { index = 8 } }
	local file = { id = "file", kind = "file", index = 10 }
	local mixed = Shared.renumber({ browser1, quote3, file, quote1, browser2 })
	assert(mixed[1].index == 2 and mixed[5].index == 4, "browser indices skip all quote indices regardless of cargo order")
	assert(mixed[1].annotation.index == 2 and mixed[5].annotation.index == 4, "nested browser annotation numbering follows cargo")
	assert(mixed[2] == quote3 and mixed[4] == quote1 and mixed[3] == file, "quote badges and unrelated cargo remain unchanged")
	assert(browser1.index == 9 and browser1.annotation.index == 9, "renumber does not mutate source annotation")
	local removed = Shared.renumber({ mixed[1], quote3, mixed[5] })
	assert(removed[1].index == 1 and removed[3].index == 2 and removed[2].index == 3, "removed quote slot becomes reusable without moving retained badge")
	local parked = "selection-restored-collisions"
	local old_q = { text = "restored passage", who = "Agent", msg_id = "old-message", note = "keep" }
	local sent = Shared.attach_quote(old_q, parked)
	local taken = Shared.take_cargo_of(parked)
	assert(#taken == 1 and taken[1].id == sent.id and #Shared.cargo_of(parked) == 0, "taking cargo parks the original sent quote")
	local fresh = Shared.attach_quote({ text = "fresh passage", who = "Agent", msg_id = "fresh-message" }, parked)
	assert(fresh.index == 1, "new draft can reuse the taken badge index")
	Shared.restore_cargo_of(parked, taken)
	local restored = Shared.cargo_of(parked)
	assert(#restored == 2 and restored[1].id == sent.id and restored[1].index == 2, "restored colliding quote keeps incoming id but receives a free index")
	assert(restored[2].id == fresh.id and restored[2].index == 1, "surviving draft quote retains its index despite restore ordering")
	assert(sent.index == 1 and taken[1].index == 1, "normalization never mutates the already-sent cargo snapshot")
	local blank = table.clone(old_q)
	blank.note = ""
	local preserved = Shared.attach_quote(blank, parked)
	assert(preserved.id == sent.id and preserved.index == 2 and preserved.note == "keep", "blank reselection preserves the saved note and normalized identity")
	Shared.note_cargo(sent.id, "", parked)
	assert(Shared.cargo_of(parked)[1].note == nil, "explicit note editing can clear a saved note")
	local omitted = table.clone(old_q)
	omitted.note = nil
	local cleared = Shared.attach_quote(omitted, parked)
	assert(cleared.id == sent.id and cleared.note == nil and #Shared.cargo_of(parked) == 2, "omitted note does not resurrect a cleared comment or duplicate restored cargo")
	local Annotation = require("@ds/annotation")
	local browser = Annotation.chip({ index = 1, element = "button", text = "Inspect" }, "restored-browser")
	Shared.push_cargo(parked, browser)
	local normalized = Shared.cargo_of(parked)[3]
	assert(normalized.id == browser.id and normalized.index == 3 and normalized.annotation.index == 3, "incoming browser collision moves cargo and annotation together after quote badges")
	assert(browser.index == 1 and browser.annotation.index == 1, "browser normalization also preserves the incoming snapshot")
	local atoms = {{ id = "browser-atom", from = 0, to = 1, data = { cargo_id = browser.id, link = Annotation.token(browser.annotation), label = "Inspect" }, style = {} }}
	local synced, changed = Shared.sync_cargo_atoms(parked, atoms)
	assert(changed and synced[1].data.link == Annotation.token(normalized.annotation), "normalized browser atom links encode the current annotation index")
	assert(synced[1].id == atoms[1].id and synced[1].data.cargo_id == browser.id and synced[1].data.label == "Inspect", "atom synchronization preserves identity and unrelated data")
	assert(atoms[1].data.link == Annotation.token(browser.annotation), "atom synchronization does not mutate the stale input snapshot")
	local again, changed_again = Shared.sync_cargo_atoms(parked, synced)
	assert(not changed_again and again == synced, "already synchronized browser atom is unchanged")
	identity_result:set(true)
end)

-- No session exists for this composer: binding must work before its first send.
local focus_id = "selection-unsent-focus"
local focus_visible = ui.state("workspace_selection_focus_visible", false)
local focus_count = ui.state("workspace_selection_focus_count", 0)
local focus_mounts = ui.state("workspace_selection_focus_mounts", 0)
local focus_cleanups = ui.state("workspace_selection_focus_cleanups", 0)
command("focus-request", function() Side.focus(focus_id):add(1) end)
command("focus-mount", function() focus_visible:set(true) end)
command("focus-hide", function() focus_visible:set(false) end)
command("focus-stale", function()
	Side.focus(focus_id):add(1)
	focus_visible:set(false)
end)
local FocusComposer = ui.component(function(): Node
	Side.bind_focus(focus_id, focus_count)
	ui.on_mount(function() focus_mounts:add(1) end)
	ui.on_cleanup(function() focus_cleanups:add(1) end)
	return ui.div { id = "selection-focus-composer", h = 1 }
end)

local Fixture = ui.component(function(): Node
return ui.column {
	w_full = true, h_full = true, theme = "zeron-dark",
	ui.presence(function(): string? return if focus_visible:get() then "composer" else nil end, function(): Node return FocusComposer {} end),
	ui.button { id = "selection-outside", label = "Outside transcript", h = 40, "Outside transcript" },
	ui.div {
		id = "selection-transcript", grow = 1, min_h = 0, w_full = true,
		Transcript {
			messages = messages, name = "workspace-selection", quote_key = KEY,
			on_attach = function(q) Shared.attach_quote(q, KEY) end,
			on_side_chat = function(q) Side.ask(KEY, "selection-owner", q) end,
		},
	},
}
end)
return Fixture {}
