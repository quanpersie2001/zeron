-- Locations are UTF-8 byte ranges in rendered text nodes, never message offsets.
local Shared = require("@app/screens/chat/shared")
local Quote = require("@self/quote")

local M = {}

function M.new(key: () -> string?, edit: (any, any, Ref) -> (), message_at: ((y: number) -> string?)?, is_lit: ((id: string?) -> boolean)?): any
	local nodes: { any } = {}
	local retired: { any } = {}
	local pending = ui.use_state(nil :: any)
	local hovered = ui.use_state(nil :: string?)
	local selected = ui.use_state({} :: { [string]: boolean })
	local serial = 0
	local mounted = ui.use_state(0)
	local function cargo(): { any }
		local k = key()
		return if k then Shared.cargo_of(k) else {}
	end
	local function ordered(message: string, text: string?): { any }
		local out = {}
		for _, node in nodes do
			if node.message == message and (text == nil or node.text == text or node.display_text == text) then
				table.insert(out, node)
			end
		end
		table.sort(out, function(a, b)
			local ae, be = a.ref:peek(), b.ref:peek()
			local ay, by = if ae then ae.y or 0 else 0, if be then be.y or 0 else 0
			if ay == by then
				local ax, bx = if ae then ae.x or 0 else 0, if be then be.x or 0 else 0
				return if ax == bx then a.order < b.order else ax < bx
			end
			return ay < by
		end)
		return out
	end
	local function copied(text: string): string
		local plain = string.gsub(string.gsub(text, utf8.char(0x2060), ""), utf8.char(0xfffc), "")
		return plain
	end
	local function bounds(node: any): any
		return if node.ref then node.ref:peek() else node.bounds
	end
	local function prune()
		local active = {}
		for _, item in cargo() do
			if item.id then active[item.id] = true end
		end
		for i = #retired, 1, -1 do
			local keep = false
			for id in retired[i].badge_ids do keep = keep or active[id] == true end
			if not keep then table.remove(retired, i) end
		end
	end
	ui.effect(prune)
	local own: any = { pending = pending }
	local by_message = ui.computed(function(): { [string]: { any } }
		local out = {}
		for _, item in cargo() do
			if item.kind ~= "annotation" or not item.quote then continue end
			local q = Quote.of_chip(item)
			local ids = {}
			if q.msg_id then ids[q.msg_id] = true end
			for _, segment in q.segments or (if q.byte_range then { q.byte_range } else {}) do
				if segment.msg_id then ids[segment.msg_id] = true end
			end
			for id in ids do
				out[id] = out[id] or {}
				table.insert(out[id], { q = q, id = item.id })
			end
		end
		return out
	end)
	function own.active(message: string): boolean
		return by_message:get()[message] ~= nil or selected:get()[message] == true
	end
	function own.select(messages: { string }): boolean
		local next = {}
		for _, message in messages do next[message] = true end
		local changed = false
		for message in next do if not selected:peek()[message] then changed = true end end
		for message in selected:peek() do if not next[message] then changed = true end end
		if changed then selected:set(next) end
		return changed
	end
	-- Rebuilt text refs exist before layout. Never capture their zero bounds.
	function own.ready(messages: { string }, valid: () -> boolean, run: () -> ())
		local tries = 0
		ui.every(16, function(): boolean
			tries += 1
			if not valid() then return false end
			-- An empty cell never gets a size, and a message may hold no text at all.
			local measured, found = true, false
			for _, message in messages do
				for _, node in nodes do
					if node.message ~= message or node.text == "" then continue end
					found = true
					local el = node.ref:peek()
					if not el or (el.width or 0) <= 0 or (el.height or 0) <= 0 then measured = false end
				end
			end
			-- Out of time, the comment still opens; it only loses its pin.
			if (measured and found) or tries >= 32 then run(); return false end
			return true
		end)
	end
	function own.register(message: string, text: string, ref: Ref, key: string): any
		serial += 1
		local node = { message = message, text = text, ref = ref, key = key, order = serial }
		table.insert(nodes, node)
		mounted:add(1)
		ui.on_cleanup(function()
			-- Keep only cargo-owned maps, never live refs or UI nodes. A parked
			-- virtual row may still copy the badge it displayed before unmount.
			if node.badge_ids and next(node.badge_ids) then
				local el = node.ref:peek()
				for i = #retired, 1, -1 do
					local old = retired[i]
					if old.message == message and old.key == key and old.key_occurrence == node.key_occurrence then table.remove(retired, i) end
				end
				table.insert(retired, {
					message = message, key = key, text = node.text, display_text = node.display_text,
					display_map = node.display_map, copied_text = node.copied_text, copied_map = node.copied_map,
					badge_ids = node.badge_ids, occurrence = node.occurrence, key_occurrence = node.key_occurrence,
					bounds = if el then { x = el.x, y = el.y, width = el.width, height = el.height } else nil,
				})
				prune()
			end
			local at = table.find(nodes, node)
			if at then table.remove(nodes, at); mounted:add(1) end
		end)
		return node
	end
	-- Each piece is either copied canonical UTF-8 bytes or inserted native text
	-- (a placeholder/badge, whose canonical start and end are identical).
	function own.layout(node: any, pieces: { any }, marks: { any }?)
		local text, map, copy, copy_map, owners, pos, copy_pos = {}, {}, {}, {}, {}, 0, 0
		if marks then
			for _, mark in marks do
				if mark.badge and mark.id then owners[mark.id] = true end
			end
		end
		local function add_copy(value: string, a: number, b: number)
			if value == "" then return end
			table.insert(copy, value)
			table.insert(copy_map, { copy_pos, copy_pos + #value, a, b })
			copy_pos += #value
		end
		for _, piece in pieces do
			if #piece.text == 0 then continue end
			table.insert(text, piece.text)
			table.insert(map, { pos, pos + #piece.text, piece.start_byte, piece.end_byte })
			pos += #piece.text
			if piece.cargo_id then owners[piece.cargo_id] = true end
			local plain = copied(piece.text)
			if plain == piece.text or piece.start_byte == piece.end_byte then
				add_copy(plain, piece.start_byte, piece.end_byte)
			else
				for at, code in utf8.codes(piece.text) do
					if code ~= 0x2060 and code ~= 0xfffc then
						local char = utf8.char(code)
						add_copy(char, piece.start_byte + at - 1, piece.start_byte + at - 1 + #char)
					end
				end
			end
		end
		node.display_text, node.display_map = table.concat(text), map
		node.copied_text, node.copied_map, node.badge_ids = table.concat(copy), copy_map, owners
		node.occurrence = table.find(ordered(node.message, node.text), node) or 1
		local keyed = {}
		for _, peer in ordered(node.message, nil) do
			if peer.key == node.key then table.insert(keyed, peer) end
		end
		node.key_occurrence = table.find(keyed, node) or 1
	end
	-- Plain/code paragraphs have no native icon/padding placeholders.
	function own.display(node: any, marks: { any })
		local badges = {}
		for _, mark in marks do
			if mark.badge then table.insert(badges, { at = mark[2], text = ` {mark.q.index or ""} `, id = mark.id }) end
		end
		table.sort(badges, function(a, b) return a.at < b.at end)
		local pieces, at = {}, 0
		for _, badge in badges do
			table.insert(pieces, { text = string.sub(node.text, at + 1, badge.at), start_byte = at, end_byte = badge.at })
			table.insert(pieces, { text = badge.text, start_byte = badge.at, end_byte = badge.at, cargo_id = badge.id })
			at = badge.at
		end
		table.insert(pieces, { text = string.sub(node.text, at + 1), start_byte = at, end_byte = #node.text })
		own.layout(node, pieces)
	end
	local function plain_offset(node: any, offset: number, copy: boolean?): number
		for _, piece in (if copy then node.copied_map else node.display_map) or {} do
			if offset >= piece[1] and offset <= piece[2] then
				return if piece[3] == piece[4] then piece[3] else piece[3] + offset - piece[1]
			end
		end
		return math.min(offset, #node.text)
	end
	local function matches(node: any, segment: any, q: any): boolean
		if (segment.msg_id or q.msg_id) ~= node.message then return false end
		if segment.node_key ~= nil and segment.key_occurrence ~= nil then
			local a, b = segment.start_byte, segment.end_byte
			if segment.node_key ~= node.key or type(a) ~= "number" or type(b) ~= "number" or b > #node.text then return false end
			-- A streamed suffix does not invalidate the selected range. The saved
			-- prefix and selected substring must still be identical at this key.
			if type(segment.node_text) ~= "string" or string.sub(node.text, 1, b) ~= string.sub(segment.node_text, 1, b) then return false end
			if segment.text and string.sub(node.text, a + 1, b) ~= segment.text then return false end
			local keyed = {}
			for _, peer in ordered(node.message, nil) do
				if peer.key == node.key then table.insert(keyed, peer) end
			end
			return segment.key_occurrence == table.find(keyed, node)
		end
		return segment.node_text == node.text and (segment.occurrence or q.occurrence or 1) == table.find(ordered(node.message, node.text), node)
	end
	function own.existing(q: any): (any?, string?)
		for _, item in cargo() do
			if item.kind == "annotation" and item.quote then
				local saved = Quote.of_chip(item)
				if Quote.same(saved, q) then return saved, item.id end
			end
		end
		return nil, nil
	end
	function own.anchor(q: any): (Ref?, any?)
		mounted:get()
		for _, segment in q.segments or (if q.byte_range then { q.byte_range } else {}) do
			for _, node in nodes do
				if matches(node, segment, q) then return node.ref, segment end
			end
		end
		return nil, nil
	end
	function own.next_index(): number
		local top = 0
		for _, item in cargo() do
			top = math.max(top, if type(item.index) == "number" then item.index else 0)
		end
		return top + 1
	end
	function own.capture(q: any, selection: any): any
		q.selection, q.selected_text = selection, selection.text
		prune()
		local located, used, last, replacements = {}, {}, {}, {}
		local function message(y: number): string?
			return if message_at then message_at(y) else q.msg_id
		end
		local sources = selection.segments
		if not sources or #sources == 0 then
			local endpoint = selection.anchor
			if selection.same_node and endpoint and endpoint.text and selection.start_byte ~= nil then
				sources = {{ node_text = endpoint.text, text = selection.text, start_byte = selection.start_byte, end_byte = selection.end_byte }}
			else
				sources = {{ text = selection.text }}
			end
		end
		for source_index, source in sources do
			local rect = (if source.rects then source.rects[1] else nil) or source.bounds
			local y = if rect then rect.y else if selection.top then selection.top.y else 0
			local msg = source.msg_id or message(y + (if rect then (rect.h or 0) / 2 else 0))
			local document = if msg then ordered(msg, nil) else {}
			local best, distance, horizontal, within, start, finish = nil, math.huge, math.huge, math.huge, nil, nil
			local function scan(candidates: { any })
				for _, node in candidates do
					local rank = table.find(document, node)
					if used[node] or (rank and rank <= (last[msg] or 0)) then continue end
					if not node.ref and best then continue end
					local el = bounds(node)
					if node.ref and (not el or (el.width or 0) <= 0 or (el.height or 0) <= 0) then continue end
					if not el or el.y == nil then
						if node.ref then continue end
						el = { y = y }
					end
					local box = rect or selection.top or { y = y }
					local cy = y + (box.h or 0) / 2
					local cx = if box.x then box.x + (box.w or 0) / 2 else nil
					-- Glyph rect containment wins, even near the end of a single line.
					-- Byte/height interpolation must never choose a different text node.
					local dy = math.max(el.y - cy, cy - el.y - (el.height or 0), 0)
					local dx = if cx and el.x then math.max(el.x - cx, cx - el.x - (el.width or 0), 0) else 0
					local function consider(a: number, b: number, near: number)
						if a < 0 or b < a or b > #node.text then return end
						if dy < distance or (dy == distance and (dx < horizontal or (dx == horizontal and near < within))) then
							best, distance, horizontal, within, start, finish = node, dy, dx, near, a, b
						end
					end
					local a, b = source.start_byte, source.end_byte
					if a ~= nil and b ~= nil then
						if source.node_text == node.display_text or (source.node_text and node.display_text and string.sub(node.display_text, 1, b) == string.sub(source.node_text, 1, b)) then a, b = plain_offset(node, a), plain_offset(node, b) end
						consider(a, b, 0)
					else
						-- Legacy text-only payload: approximate only the occurrence *within*
						-- a geometrically matched node; never use that estimate as its bounds.
						local at = 1
						local display = node.copied_text or node.text
						while source.text and source.text ~= "" do
							local s, e = string.find(display, source.text, at, true)
							if not s then break end
							local fraction = (s - 1) / math.max(1, #display)
							local near = if (el.height or 0) <= (box.h or 24) * 1.5 and box.x and el.x
								then math.abs(el.x + fraction * (el.width or 0) - box.x)
								else math.abs(el.y + fraction * (el.height or 0) - y)
							consider(plain_offset(node, s - 1, true), plain_offset(node, e, true), near)
							at = e + 1
						end
					end
				end
			end
			if msg then
				local exact, grown = {}, {}
				for _, node in ordered(msg, nil) do
					local shown = node.display_text or node.text
					if source.node_text == nil or node.text == source.node_text or shown == source.node_text then
						table.insert(exact, node)
					elseif #shown > #source.node_text and string.sub(shown, 1, #source.node_text) == source.node_text then
						-- Only a paragraph that grew after the native selection.
						table.insert(grown, node)
					end
				end
				scan(exact)
				if not best then scan(grown) end
			end
			-- Geometry's valid live match is authoritative, even when another
			-- message's retained display happens to share this native prefix.
			if not best then
				local parked = {}
				for _, node in retired do
					local native_match = source.node_text and string.sub(node.display_text, 1, #source.node_text) == source.node_text
					local legacy_match = not source.node_text and (msg == nil or node.message == msg) and source.text == node.copied_text
					if not used[node] and (source.msg_id == nil or source.msg_id == node.message) and (native_match or legacy_match) then
						table.insert(parked, node)
					end
				end
				if #parked == 1 then
					msg = parked[1].message
					document = ordered(msg, nil)
					scan(parked)
				end
			end
			if best then
				used[best] = true
				if best.ref then last[msg] = table.find(document, best) end
				replacements[source_index] = string.sub(best.text, start + 1, finish)
				local el = bounds(best)
				local peers, keyed = ordered(msg, best.text), {}
				for _, peer in ordered(msg, nil) do
					if peer.key == best.key then table.insert(keyed, peer) end
				end
				local tail_rect = (if source.rects and #source.rects > 0 and source.rects[#source.rects].x ~= nil then source.rects[#source.rects] else nil) or selection.bottom or rect
				local end_x = if el and tail_rect and tail_rect.x and el.x then (tail_rect.x + (tail_rect.w or 0)) - el.x else nil
				local end_y = if el and tail_rect and tail_rect.y and el.y then math.clamp(tail_rect.y - el.y, 0, math.max(0, (el.height or 0) - (tail_rect.h or 24))) else nil
				local end_w = if el then el.width else nil
				table.insert(located, { msg_id = msg, node_text = best.text, start_byte = start, end_byte = finish, text = string.sub(best.text, start + 1, finish), line_y = if el then math.max(0, y - el.y) else 0, line_x = if el and rect and rect.x and el.x then rect.x - el.x else 0, end_x = end_x, end_y = end_y, end_w = end_w, node_key = best.key, key_occurrence = if best.ref then table.find(keyed, best) or 1 else best.key_occurrence, occurrence = if best.ref then table.find(peers, best) or 1 else best.occurrence })
			end
		end
		-- Only unmatched copy gaps can contain parked rows. Never reinterpret
		-- a successfully mapped passage: its numbers may be genuine text.
		local known, copies = table.clone(retired), {}
		for _, node in nodes do
			if node.badge_ids and next(node.badge_ids) then table.insert(known, node) end
		end
		for _, node in known do
			local raw = node.copied_text
			if raw == node.text or raw == "" then continue end
			local prior = copies[raw]
			copies[raw] = if prior == nil or prior == node.text then node.text else false
		end
		local function sanitize_gap(text: string): string
			-- A unique, complete known display copy on full line boundaries is
			-- bounded evidence for an old parked row. Interior substring matches
			-- or partial/ambiguous copies stay untouched to avoid altering text.
			local intervals = {}
			for raw, clean in copies do
				local first = string.find(selection.text, raw, 1, true)
				local unique = first ~= nil and not string.find(selection.text, raw, first + 1, true)
				local at = 1
				while true do
					local a, b = string.find(text, raw, at, true)
					if not a then break end
					local start_ok = a == 1 or string.sub(text, a - 1, a - 1) == "\n"
					local end_ok = b == #text or string.sub(text, b + 1, b + 1) == "\n"
					table.insert(intervals, { a = a, b = b, clean = clean, valid = start_ok and end_ok and unique and clean ~= false })
					at = a + 1
				end
			end
			-- Compare intervals against the original gap, never a prior replacement.
			-- Distinct complete copies can overlap and disagree about genuine digits.
			for i, a in intervals do
				for j = i + 1, #intervals do
					local b = intervals[j]
					if a.a <= b.b and b.a <= a.b then a.valid, b.valid = false, false end
				end
			end
			table.sort(intervals, function(a, b) return a.a < b.a end)
			local parts, at = {}, 1
			for _, part in intervals do
				if not part.valid then continue end
				table.insert(parts, string.sub(text, at, part.a - 1))
				table.insert(parts, part.clean)
				at = part.b + 1
			end
			table.insert(parts, string.sub(text, at))
			return table.concat(parts)
		end
		-- Replace only mapped node selections, preserving every original inter-node
		-- separator and unmapped passage. Never strip a numeric pattern from text.
		local pieces, cursor = {}, 1
		for i, source in sources do
			local raw = if source.node_text and source.start_byte ~= nil then string.sub(source.node_text, source.start_byte + 1, source.end_byte) else source.text or ""
			raw = copied(raw)
			if raw == "" then continue end
			local a, b = string.find(selection.text, raw, cursor, true)
			if not a then break end
			table.insert(pieces, sanitize_gap(string.sub(selection.text, cursor, a - 1)))
			table.insert(pieces, if replacements[i] then replacements[i] else sanitize_gap(raw))
			cursor = b + 1
		end
		table.insert(pieces, sanitize_gap(string.sub(selection.text, cursor)))
		q.text = table.concat(pieces)
		if #located > 0 then
			q.segments = located
			q.msg_id = located[1].msg_id
			q.occurrence = located[1].occurrence
			if #located == 1 then q.byte_range = located[1] end
		end
		return q
	end
	function own.marks(node: any): { any }
		local out = {}
		local function add(q: any, id: string?)
			local segments = q.segments or (if q.byte_range then { q.byte_range } else {})
			for i, segment in segments do
				if matches(node, segment, q) then
					local a, b = segment.start_byte, segment.end_byte
					if type(a) == "number" and type(b) == "number" and a >= 0 and b > a and b <= #node.text then
						table.insert(out, {
							a + 1,
							b,
							q = q,
							id = id,

							badge = i == #segments,
							pin = if segment.end_x ~= nil and segment.end_y ~= nil then { x = segment.end_x, y = segment.end_y, w = segment.end_w } else nil,
						})
					end
				end
			end
		end
		for _, item in by_message:get()[node.message] or {} do add(item.q, item.id) end
		local p = pending:get()
		if p then
			local q = table.clone(p)
			q.index = own.next_index()
			add(q, nil)
		end
		return out
	end
	function own.lit(id: string?): boolean
		return (id ~= nil and hovered:get() == id) or (if is_lit then is_lit(id) else id == nil)
	end
	function own.hover(id: string?, leaving: string?)
		if id ~= nil then
			hovered:set(id)
		elseif leaving == nil or hovered:peek() == leaving then
			hovered:set(nil)
		end
	end
	function own.signature(node: any): string
		local el = if node and node.ref then node.ref:peek() else nil
		if el and el.width and el.width > 0 then
			node._w, node._h = el.width, el.height
		end
		local bits = {}
		for _, mark in own.marks(node) do
			table.insert(bits, `{mark[1]}:{mark[2]}:{mark.q.index}:{mark.id or "pending"}`)
		end
		return table.concat(bits, "|")
	end
	function own.badge_signature(node: any): string
		local bits = {}
		local function add(q: any, id: string?)
			local segments = q.segments or (if q.byte_range then { q.byte_range } else {})
			local n = #segments
			if n == 0 then return end
			local segment = segments[n]
			if matches(node, segment, q) then
				local a, b = segment.start_byte, segment.end_byte
				if type(a) == "number" and type(b) == "number" and a >= 0 and b > a and b <= #node.text then
					local px = if segment.end_x then math.floor(segment.end_x + 0.5) else -1
					local py = if segment.end_y then math.floor(segment.end_y + 0.5) else -1
					table.insert(bits, `{a + 1}:{b}:{q.index}:{id or "pending"}:{px}:{py}`)
				end
			end
		end
		for _, item in by_message:get()[node.message] or {} do add(item.q, item.id) end
		local p = pending:get()
		if p then
			local q = table.clone(p)
			q.index = own.next_index()
			add(q, nil)
		end
		return table.concat(bits, "|")
	end
	function own.edit(mark: any, ref: Ref)
		for _, item in cargo() do
			if item.id == mark.id then edit(Quote.of_chip(item), mark.id, ref); return end
		end
		edit(mark.q, mark.id, ref)
	end
	function own.save(id: string, note: string)
		Shared.note_cargo(id, note, key())
	end
	function own.remove(id: string)
		local k = key()
		if k then
			Shared.remove_cargo_of(k, id)
		else
			Shared.remove_cargo(id)
		end
	end
	return own
end

return M
