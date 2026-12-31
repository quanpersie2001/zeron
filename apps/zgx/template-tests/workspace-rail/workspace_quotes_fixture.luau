-- Run against ui with the workspace-rail overlay applied (as the desktop loads it).
ui.theme.strict("warn")
require("@ds/tokens").setup()
require("./cloud_stub")
local Inline = require("@ds/inline_quotes")
local Quote = require("@ds/quote")
local Markdown = require("@ds/markdown")
local UserMessage = require("@ds/user_message")
local Shared = require("@app/screens/chat/shared")
local Transcript = require("@ds/transcript").Transcript
local Selection = require("@ds/selection_menu")

local REPEAT = "repeat café repeat"
local CODE = "local café = 1\nprint(café)"
local USER = "plain user café text"
local RICH = "Renamed café tail"
local result = ui.state("workspace_quotes_unit", false)
local stats = ui.state("workspace_quotes_stats", {} :: any)
local edited = ui.state("workspace_quotes_edit", {} :: any)
local query = ui.state("workspace_quotes_find", "")
local mapped = ui.state("workspace_quotes_map", {} :: any)
local sanitization = ui.state("workspace_quotes_sanitized", {} :: any)
local suffix = ui.state("workspace_quotes_suffix", "")
local find_enabled = ui.state("workspace_quotes_find_enabled", true)
local source_shown = ui.state("workspace_quotes_source_shown", true)
local parked_result = ui.state("workspace_quotes_parked", {} :: any)
local attributed = ui.state("workspace_quotes_attributed", {} :: any)

local commands: { [string]: () -> () } = {}
for _, id in { "unit", "inspect", "repeat", "code", "user", "clear", "find", "rich", "sanitize", "list", "middle", "legacy", "park", "parked", "parked-native", "parked-ambiguous", "live-prefix", "parked-gap", "without-find", "append", "attribution", "attribution-user" } do
	local name = `quotes.{id}`
	ui.command { id = name, title = name, run = function() commands[name]() end }
end
local function command(props: any)
	commands[props.id] = props.run
end

local Attribution = ui.component(function(): Node
	local viewport = ui.ref()
	local collected = {}
	local selected: any = nil
	Selection.read = function() return selected end
	Selection.clear = function() selected = nil end
	local make = Inline.new
	Inline.new = function(...)
		local own = make(...)
		own.select({ "attribution-user", "attribution-assistant" })
		local register = own.register
		own.register = function(...)
			local node = register(...)
			table.insert(collected, node)
			return node
		end
		return own
	end
	local function payload(user_only: boolean)
		local user, assistant
		for _, node in collected do
			if node.message == "attribution-user" then user = node end
			if node.message == "attribution-assistant" then assistant = node end
		end
		user, assistant = assert(user), assert(assistant)
		local function rect(node: any)
			local el = assert(node.ref:peek())
			return { x = el.x, y = el.y, w = el.width, h = el.height }
		end
		local shown, offscreen = rect(assistant), rect(user)
		assert(offscreen.y + offscreen.h <= assert(viewport:peek()).y, "user glyphs are offscreen but their node remains mounted")
		local segments = {{ node_text = user.text, start_byte = 0, end_byte = #user.text, rects = {}, bounds = offscreen }}
		if not user_only then table.insert(segments, { node_text = assistant.text, start_byte = 0, end_byte = #assistant.text, rects = { shown }, bounds = shown }) end
		local text = user.text .. (if user_only then "" else "\n\n" .. assistant.text)
		selected = { text = text, top = shown, bottom = shown, segments = segments }
	end
	command { id = "quotes.attribution", title = "Select offscreen user through painted assistant", run = function() payload(false) end }
	command { id = "quotes.attribution-user", title = "Select only the offscreen user", run = function() payload(true) end }
	local tree = Transcript {
		messages = ui.use_state({
			{ id = "attribution-user", role = "user", text = "offscreen user words", at = "Yesterday" },
			{ id = "attribution-assistant", role = "assistant", text = "painted assistant words", model = "Fixture Agent", at = "Today" },
		} :: { any }),
		name = "workspace-attribution", quote_key = "quotes-attribution", ref = viewport,
		on_attach = function(q) Shared.attach_quote(q, "quotes-attribution"); attributed:set(q) end,
	}
	Inline.new = make
	return tree
end)

local Fixture = ui.component(function(): Node
	local function fake(y: number, x: number?): any
		return { peek = function() return { y = y, x = x or 0, height = 24 } end }
	end
	local unit = Inline.new(function() return "quotes-unit" end, function() end, function(y)
		return if y >= 400 then "table" else if y >= 300 then "b" else "a"
	end)
	local a = unit.register("a", REPEAT, fake(10), "same-key")
	local b = unit.register("a", REPEAT, fake(110), "same-key")
	local c = unit.register("b", REPEAT, fake(310), "same-key")
	local literal = unit.register("a", "v1 7 item", fake(160), "literal-number")
	local badge_like_text = unit.register("a", REPEAT .. " 7 ", fake(210), "genuine-number")
	local overlap_short = unit.register("overlap-a", "Step ", fake(510), "overlap-short")
	local overlap_long = unit.register("overlap-b", "Step 1 done ", fake(610), "overlap-long")
	local left = unit.register("table", "cell", fake(410, 10), "table-key")
	local right = unit.register("table", "cell", fake(410, 100), "table-key")
	local side = Inline.new(function() return "quotes-side-unit" end, function() end)
	local side_node = side.register("a", REPEAT, fake(110), "same-key")
	local function segment(y: number, start: number?, finish: number?): any
		return { node_text = REPEAT, start_byte = start or 0, end_byte = finish or #REPEAT, rects = {{ y = y, h = 12 }} }
	end
	command {
		id = "quotes.unit", title = "Check exact quote locations",
		run = function()
			local q = unit.capture({ text = "repeat", who = "Agent", msg_id = "a" }, {
				text = "repeat", top = { y = 110 }, segments = { segment(110, 13, 19) },
			})
			assert(q.byte_range.start_byte == 13 and q.byte_range.end_byte == 19, "UTF8 node bytes")
			assert(q.segments[1].key_occurrence == 2, "same-key occurrence")
			Shared.set_cargo_of("quotes-unit", { Quote.chip(q, "exact"), { kind = "annotation", index = 12 } })
			assert(#unit.marks(a) == 0 and #unit.marks(b) == 1 and #unit.marks(c) == 0, "no repeated-phrase fanout")
			assert(#side.marks(side_node) == 0, "transcript cargo scope")
			b.text ..= " appended suffix"
			assert(#unit.marks(a) == 0 and #unit.marks(b) == 1, "streaming keeps the selected range and exact colliding-key occurrence")
			b.text = REPEAT
			unit.pending:set(q)
			assert(unit.marks(b)[2].q.index == 13, "max cargo index plus one")
			unit.pending:set(nil)
			unit.display(b, {{ 7, 12, badge = true, q = { index = 1 } }})
			local again = unit.capture({ text = "repeat", who = "Agent", msg_id = "a" }, {
				text = "repeat", top = { y = 110 }, segments = {{ node_text = b.display_text, start_byte = 16, end_byte = 22, rects = {{ y = 110 }} }},
			})
			assert(again.byte_range.start_byte == 13 and again.byte_range.end_byte == 19, "badge bytes are not passage bytes")
			local old = unit.capture({ text = "repeat", who = "Agent", msg_id = "a" }, { text = "repeat", top = { y = 126 } })
			assert(old.occurrence == 2 and old.byte_range.start_byte == 13, "old selection shape selects one nearest occurrence")
			local multi = unit.capture({ text = REPEAT .. REPEAT .. REPEAT, who = "Several messages", msg_id = "a" }, {
				text = REPEAT .. REPEAT .. REPEAT, top = { y = 10 }, segments = { segment(10), segment(10), segment(310) },
			})
			assert(#multi.segments == 3, "one distinct node per selected segment")
			assert(multi.segments[1].key_occurrence == 1 and multi.segments[2].key_occurrence == 2, "document order despite tied geometry")
			assert(multi.msg_id == "a" and multi.segments[3].msg_id == "b" and multi.who == "Several messages", "per-message segment identity")
			Shared.set_cargo_of("quotes-unit", { Quote.chip(multi, "multi") })
			assert(#unit.marks(a) == 1 and #unit.marks(b) == 1 and #unit.marks(c) == 1, "multi-message persisted marks")
			assert(not unit.marks(a)[1].badge and unit.marks(c)[1].badge, "one badge at the passage end")
			unit.save("multi", "edited note")
			assert(Shared.cargo_of("quotes-unit")[1].note == "edited note", "keyed note editing")
			local cell = unit.capture({ text = "cell", who = "Agent", msg_id = "table" }, {
				text = "cell", top = { y = 410, x = 100 }, segments = {{ node_text = "cell", start_byte = 0, end_byte = 4, rects = {{ y = 410, x = 100 }} }},
			})
			Shared.set_cargo_of("quotes-unit", { Quote.chip(cell, "cell") })
			assert(#unit.marks(left) == 0 and #unit.marks(right) == 1, "identical table cells on one line use their horizontal location")
			unit.display(b, {{ 1, #REPEAT, badge = true, q = { index = 7 } }})
			unit.display(literal, {{ 1, #literal.text, badge = true, q = { index = 7 } }})
			local selected = b.display_text .. "\n\n" .. literal.display_text
			local sanitized = unit.capture({ text = selected, who = "Agent", msg_id = "a" }, {
				text = selected, top = { y = 110 }, segments = {
					{ node_text = b.display_text, start_byte = 0, end_byte = #b.display_text, rects = {{ y = 110 }} },
					{ node_text = literal.display_text, start_byte = 0, end_byte = #literal.display_text, rects = {{ y = 160 }} },
				},
			})
			assert(sanitized.text == REPEAT .. "\n\nv1 7 item", "sanitization preserves separators and genuine numbers")
			q.index = 7
			Shared.set_cargo_of("quotes-unit", { Quote.chip(q, "known-badge") })
			unit.display(b, {{ 1, #REPEAT, badge = true, q = { index = 7 }, id = "known-badge" }})
			local genuine = unit.capture({ text = badge_like_text.text, who = "Agent", msg_id = "a" }, {
				text = badge_like_text.text, top = { y = 210 }, segments = {{ node_text = badge_like_text.text, start_byte = 0, end_byte = #badge_like_text.text, rects = {{ y = 210 }} }},
			})
			assert(genuine.text == badge_like_text.text, "mapped genuine text is not reinterpreted using another node's badge map")
			unit.layout(overlap_short, {
				{ text = "Step ", start_byte = 0, end_byte = 5 },
				{ text = "1 ", start_byte = 5, end_byte = 5, cargo_id = "short-badge" },
			})
			unit.layout(overlap_long, {
				{ text = "Step 1 done ", start_byte = 0, end_byte = 12 },
				{ text = "2 ", start_byte = 12, end_byte = 12, cargo_id = "long-badge" },
			})
			local ambiguous = "Step 1 done 2 "
			local untouched = unit.capture({ text = ambiguous, who = "Agent", msg_id = "a" }, { text = ambiguous, top = { y = 10 } })
			assert(untouched.text == ambiguous, "overlapping complete display copies cannot remove another passage's genuine number")
			local short_ab = unit.register("short-msg", "ab", { peek = function() return nil end } :: any, "p:ab")
			unit.layout(short_ab, {
				{ text = "a", start_byte = 0, end_byte = 1 },
				{ text = " 1 ", start_byte = 1, end_byte = 1, cargo_id = "ab-badge" },
				{ text = "b", start_byte = 1, end_byte = 2 },
			})
			local unrelated_parked = "data 1 bytes"
			local preserved_gap = unit.capture({ text = unrelated_parked, who = "Agent", msg_id = "other-msg" }, { text = unrelated_parked, top = { y = 300 } })
			assert(preserved_gap.text == unrelated_parked, "parked gap cleanup must never replace an interior substring matching a short badge display")
			local Annotation = require("@ds/annotation")
			local Carried = require("@app/screens/chat/carried")
			local browser = Annotation.chip({ index = 2, element = "button", text = "Save" }, "mix-browser")
			local quote_item = Quote.chip({ text = "quoted text", who = "Agent", index = 1, note = "check" }, "mix-quote")
			local mixed_pack = Carried.pack({ browser, quote_item }, "hello", "hello")
			local mixed_text = Carried.text("hello", mixed_pack)
			local ann_pos = assert(string.find(mixed_text, Annotation.token(browser.annotation), 1, true), "browser annotation token serialized")
			local quote_pos = assert(string.find(mixed_text, Quote.HEADER, 1, true), "quote header serialized")
			assert(ann_pos < quote_pos, "browser annotations must precede quotes so chat.rs strips quotes before annotations")
			Shared.show("restore-nav-b")
			Shared.text:set("")
			Shared.set_cargo_of("restore-nav-b", {})
			Shared.restore_draft_of("restore-nav-a", "failed draft A", {}, { quote_item })
			assert(Shared.text:peek() == "", "failed send restore for chat A must not overwrite active chat B text")
			assert(#Shared.cargo_of("restore-nav-b") == 0, "failed send restore for chat A must not pollute active chat B cargo")
			Shared.show("restore-nav-a")
			assert(Shared.text:peek() == "failed draft A", "switching back to chat A restores its failed raw draft")
			assert(#Shared.cargo_of("restore-nav-a") == 1, "switching back to chat A restores its failed quote cargo")
			result:set(true)
		end,
	}

	local mounted: { any } = {}
	local own = Inline.new(function() return "quotes-render" end, function(q, id)
		edited:set({ id = id, note = q.note or "" })
	end, function(y: number): string?
		for _, node in mounted do
			local el = node.ref:peek()
			if el and el.y and el.height and y >= el.y and y < el.y + el.height then return node.message end
		end
		return nil
	end)
	local register = own.register
	own.register = function(message, text, ref, key)
		local node = register(message, text, ref, key)
		table.insert(mounted, node)
		ui.on_cleanup(function()
			local at = table.find(mounted, node)
			if at then table.remove(mounted, at) end
		end)
		return node
	end
	local isolated = Inline.new(function() return "quotes-isolated" end, function() end)
	local function inspect()
		local out = { total = 0, repeated = 0, code = 0, user = 0, streamed = 0, list = {} }
		for _, node in mounted do
			local n = #own.marks(node)
			out.total += n
			if node.text == REPEAT then out.repeated += n end
			if node.text == CODE then out.code += n end
			if node.text == USER then out.user += n end
			if node.text == REPEAT .. " appended" then out.streamed += n end
			if node.message == "list-message" then table.insert(out.list, { y = node.ref:peek().y, count = n }) end
		end
		table.sort(out.list, function(a, b) return a.y < b.y end)
		stats:set(out)
	end
	command { id = "quotes.inspect", title = "Inspect quote rendering", run = inspect }
	command { id = "quotes.find", title = "Find in quoted text", run = function() query:set("café") end }
	command { id = "quotes.without-find", title = "Remount without Find", run = function() find_enabled:set(false) end }
	command { id = "quotes.append", title = "Append a streaming suffix", run = function() suffix:set(" appended") end }
	local function attach(text: string, occurrence: number)
		local found = {}
		for _, node in mounted do
			if node.text == text then table.insert(found, node) end
		end
		table.sort(found, function(a, b) return a.ref:peek().y < b.ref:peek().y end)
		local node = assert(found[occurrence], "expected mounted quote text")
		local y = assert(node.ref:peek()).y
		local s = { text = text, top = { y = y }, segments = {{ node_text = text, start_byte = 0, end_byte = #text, rects = {{ y = y }} }} }
		local q = own.capture({ text = text, who = "Agent", msg_id = node.message, note = "saved comment" }, s)
		Shared.attach_quote(q, "quotes-render")
		inspect()
	end
	command { id = "quotes.repeat", title = "Attach second paragraph", run = function() attach(REPEAT, 2) end }
	command { id = "quotes.code", title = "Attach highlighted code", run = function() attach(CODE, 1) end }
	command { id = "quotes.user", title = "Attach plain user text", run = function() attach(USER, 1) end }
	command { id = "quotes.clear", title = "Remove quote cargo", run = function() Shared.set_cargo_of("quotes-render", {}); inspect() end }
	command { id = "quotes.middle", title = "Attach a word inside a paragraph", run = function()
		for _, node in mounted do
			if node.message ~= "render-message" or node.text ~= REPEAT then continue end
			local el = assert(node.ref:peek())
			local rect = { x = el.x, y = el.y, w = el.width, h = 24 }
			local q = own.capture({ text = "repeat", who = "Agent", msg_id = node.message }, {
				text = "repeat", top = rect, segments = {{ node_text = node.display_text, start_byte = 0, end_byte = 6, rects = { rect } }},
			})
			Shared.attach_quote(q, "quotes-render")
			return
		end
		error("expected paragraph")
	end }
	command { id = "quotes.legacy", title = "Reselect a real badge with an old payload", run = function()
		for _, node in mounted do
			if #own.marks(node) == 0 then continue end
			local el = assert(node.ref:peek())
			local selected = string.gsub(node.display_text, utf8.char(0x2060), "")
			local rect = { x = el.x, y = el.y, w = el.width, h = 24 }
			local q = own.capture({ text = selected, who = "Agent", msg_id = node.message }, { text = selected, top = rect, bottom = rect })
			sanitization:set({ selected = selected, quote = q })
			return
		end
		error("expected quoted paragraph")
	end }
	local snapshot: any = nil
	command { id = "quotes.park", title = "Unmount the badge-bearing virtual text", run = function()
		for _, node in mounted do
			if #own.marks(node) == 0 then continue end
			local el = assert(node.ref:peek())
			snapshot = { native = node.display_text, copy = string.gsub(node.display_text, utf8.char(0x2060), ""), message = node.message, bounds = { x = el.x, y = el.y, w = el.width, h = el.height } }
			source_shown:set(false)
			return
		end
		error("expected quoted paragraph before parking")
	end }
	local function capture_parked(native: boolean, ambiguous: boolean?)
		local raw = snapshot.copy .. "\n\n" .. (if ambiguous then snapshot.copy else "parked continuation 1")
		local selection: any = { text = raw, top = snapshot.bounds, bottom = snapshot.bounds }
		if native then selection.segments = {{ node_text = snapshot.native, start_byte = 0, end_byte = #snapshot.native, bounds = snapshot.bounds, rects = {} }} end
		local q = own.capture({ text = raw, who = "Agent", msg_id = snapshot.message }, selection)
		parked_result:set({ raw = raw, quote = q })
	end
	command { id = "quotes.parked", title = "Copy parked text with old metadata", run = function() capture_parked(false) end }
	command { id = "quotes.parked-native", title = "Copy parked text with node metadata", run = function() capture_parked(true) end }
	command { id = "quotes.parked-ambiguous", title = "Keep ambiguous parked copies unchanged", run = function() capture_parked(false, true) end }
	local function capture_live(message: string, with_gap: boolean)
		local node
		for _, candidate in mounted do
			if candidate.message == message then node = candidate; break end
		end
		node = assert(node, "mounted destination message")
		local el = assert(node.ref:peek())
		local rect = { x = el.x, y = el.y, w = el.width, h = el.height }
		local text = if with_gap then snapshot.copy .. "\n\n" .. node.text else node.text
		if not with_gap then assert(string.sub(snapshot.native, 1, #node.display_text) == node.display_text, "retired native prefix collides with genuine live text") end
		local q = own.capture({ text = text, who = "Agent", msg_id = message }, {
			text = text, top = rect, bottom = rect,
			segments = {{ node_text = node.display_text, start_byte = 0, end_byte = #node.display_text, rects = { rect }, bounds = rect }},
		})
		parked_result:set({ raw = text, quote = q })
	end
	command { id = "quotes.live-prefix", title = "Keep geometry's live genuine-number selection", run = function() capture_live("genuine-message", false) end }
	command { id = "quotes.parked-gap", title = "Sanitize a complete parked copy before another message", run = function() capture_live("gap-message", true) end }

	command { id = "quotes.rich", title = "Attach after a renamed icon chip", run = function()
		local node
		for _, candidate in mounted do
			if candidate.text == RICH then node = candidate; break end
		end
		node = assert(node, "resolved rendered chip label")
		local native = node.display_text
		local at = assert(string.find(native, "tail", 1, true))
		local el = assert(node.ref:peek())
		local rect = { x = el.x, y = el.y, w = el.width, h = 24 }
		local q = own.capture({ text = "tail", who = "Agent", msg_id = node.message }, {
			text = "tail", top = rect, segments = {{ node_text = native, start_byte = at - 1, end_byte = at + 3, rects = { rect } }},
		})
		Shared.attach_quote(q, "quotes-render")
		mapped:set({ native = native, canonical = node.text, quote = q })
	end }
	command { id = "quotes.sanitize", title = "Reselect text containing a badge", run = function()
		for _, node in mounted do
			if #own.marks(node) == 0 then continue end
			local native, el = node.display_text, assert(node.ref:peek())
			-- Native selected_text drops layout placeholders, but not badge glyphs.
			local selected = string.gsub(native, utf8.char(0x2060), "")
			local rect = { x = el.x, y = el.y, w = el.width, h = 24 }
			local q = own.capture({ text = selected, who = "Agent", msg_id = node.message }, {
				text = selected, top = rect, segments = {{ node_text = native, start_byte = 0, end_byte = #native, rects = { rect } }},
			})
			sanitization:set({ native = native, selected = selected, quote = q })
			return
		end
		error("expected a quoted rendered node")
	end }
	command { id = "quotes.list", title = "Select the end of the second identical list item", run = function()
		local found = {}
		for _, node in mounted do
			if node.message == "list-message" and node.text == REPEAT then table.insert(found, node) end
		end
		table.sort(found, function(a, b) return a.ref:peek().y < b.ref:peek().y end)
		local node = assert(found[2], "second repeated list item")
		local el = assert(node.ref:peek())
		local rect = { x = el.x, y = el.y, w = el.width, h = 12 }
		local q = own.capture({ text = "repeat", who = "Agent", msg_id = node.message }, {
			text = "repeat", top = rect, segments = {{ node_text = node.display_text, start_byte = 13, end_byte = 19, rects = { rect } }},
		})
		Shared.attach_quote(q, "quotes-render")
	end }

	return ui.column {
		w_full = true, h_full = true, theme = "zeron-dark", p = "$space.4", gap = "$space.4",
		ui.column {
			id = "quotes-main", w_full = true, provide = { inline_quotes = own, message = "render-message" },
			ui.presence(function()
				return if not source_shown:get() then nil else if find_enabled:get() then "find" else "plain"
			end, function(kind: string)
				return Markdown {
					text = function() return REPEAT .. "\n\n" .. REPEAT .. suffix:get() .. "\n\n```lua\n" .. CODE .. "\n```" end,
					group = "render-main", veil = true, key = "quotes-fixture-veil", veil_seed = true,
					find = if kind == "find" then { key = "different-find-context", query = function() return query:get() end, current = function() return nil end } else nil,
				}
			end, { w_full = true, min_w = 0 }),
		},
		ui.column {
			id = "quotes-rich", w_full = true, provide = { inline_quotes = own, message = "rich-message" },
			Markdown { text = "[source](zeron-chat:fixture-chat) tail", group = "render-rich", link_chip = function() return { chat = { title = "Renamed café" } } end },
		},
		ui.column {
			id = "quotes-list", w_full = true, provide = { inline_quotes = own, message = "list-message" },
			Markdown { text = "- " .. REPEAT .. "\n- " .. REPEAT, group = "render-list" },
		},
		ui.column {
			id = "quotes-genuine", w_full = true, provide = { inline_quotes = own, message = "genuine-message" },
			Markdown { text = REPEAT, group = "render-genuine" },
		},
		ui.column {
			id = "quotes-gap", w_full = true, provide = { inline_quotes = own, message = "gap-message" },
			Markdown { text = "mounted B keeps genuine 1", group = "render-gap" },
		},
		ui.column {
			id = "quotes-user", w_full = true, provide = { inline_quotes = own, message = "user-message" },
			UserMessage { id = "user-message", text = USER },
		},
		ui.column {
			id = "quotes-side", w_full = true, provide = { inline_quotes = isolated, message = "render-message" },
			Markdown { text = REPEAT, group = "render-main" },
		},
		ui.div { id = "quotes-attribution", w_full = true, h = 80, Attribution {} },
	}
end)
return Fixture {}
