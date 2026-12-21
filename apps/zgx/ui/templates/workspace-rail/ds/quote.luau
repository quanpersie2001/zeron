local M = {}

export type Quote = {
	text: string,
	who: string,
	from: string?,
	index: number?,
	note: string?,
	msg_id: string?,
	occurrence: number?,
	byte_range: { start_byte: number, end_byte: number, node_text: string? }?,
	segments: { any }?,
	selection: any?,
	selected_text: string?,
}

local EXCERPT = 72

function M.excerpt(text: string, most: number?): string
	local line = string.gsub(string.gsub(text, "%s+", " "), "^ ", "")
	line = string.gsub(line, " $", "")
	local limit = most or EXCERPT
	if utf8.len(line) == nil or (utf8.len(line) :: number) <= limit then
		return line
	end
	local cut = string.sub(line, 1, (utf8.offset(line, limit + 1) :: number) - 1)
	local word = string.match(cut, "^(.*%S)%s+%S*$")
	return `{word or cut}…`
end

function M.flat(text: string): string
	local line = string.gsub(string.gsub(text, "%s+", " "), "^ ", "")
	return string.sub(line, 1, 240)
end

function M.lead(selected: string, source: string): string
	local head = string.match(selected, "^[^\n]+")
	if not head then
		return ""
	end
	local at = string.find(source, string.sub(head, 1, 12), 1, true)
	if not at then
		return ""
	end
	local from = at
	while from > 1 and string.match(string.sub(source, from - 1, from - 1), "[%w_'\128-\255]") do
		from -= 1
	end
	return string.sub(source, from, at - 1)
end

function M.line(q: Quote): string
	return `> {q.who}: {M.excerpt(q.text)}`
end

function M.add(draft: string, line: string): string
	local base = string.gsub(draft, "%s+$", "")
	if base == "" then
		return `{line}\n\n`
	end
	return `{base}\n\n{line}\n\n`
end

function M.kept(draft: string, quotes: { [string]: string }): { [string]: string }
	local out = {}
	for line, text in quotes do
		if string.find(draft, line, 1, true) then
			out[line] = text
		end
	end
	return out
end

function M.expand(draft: string, quotes: { [string]: string }): string
	local out = draft
	for line, text in quotes do
		local at, to = string.find(out, line, 1, true)
		if at and to then
			local who = string.match(line, "^> (.-): ") or ""
			local body = string.gsub(string.gsub(text, "%s+$", ""), "\n", "\n> ")
			out = `{string.sub(out, 1, at - 1)}> {who}:\n> {body}{string.sub(out, to + 1)}`
		end
	end
	return out
end

function M.label(q: Quote): string
	local place = M.where(q)
	return if q.index then `[{q.index}] {place}` else place
end

function M.meta(q: Quote): string
	local text = M.flat(q.text)
	return if q.note and q.note ~= "" then `{text} · Comment: {M.excerpt(q.note)}` else text
end

function M.chip(q: Quote, id: string): { [string]: any }
	return {
		id = id,
		kind = "annotation",
		name = if q.index then M.label(q) else q.who,
		who = q.who,
		meta = M.meta(q),
		quote = q.text,
		from = q.from,
		index = q.index,
		note = q.note,
		msg_id = q.msg_id,
		occurrence = q.occurrence,
		byte_range = q.byte_range,
		segments = q.segments,
		selection = q.selection,
		selected_text = q.selected_text,
	}
end

function M.of_chip(item: any): Quote
	return {
		text = item.quote,
		who = item.who or item.name,
		from = item.from,
		index = item.index,
		note = item.note,
		msg_id = item.msg_id,
		occurrence = item.occurrence,
		byte_range = item.byte_range,
		segments = item.segments,
		selection = item.selection,
		selected_text = item.selected_text,
	}
end

M.HEADER = "Selected from this conversation:"

function M.where(q: Quote): string
	return if q.from then `{q.who}, {q.from}` else q.who
end

function M.with_quotes(text: string, quotes: { Quote }): string
	if #quotes == 0 then
		return text
	end
	local lines: { string } = {}
	for _, q in quotes do
		local body = string.gsub(string.gsub(q.text, "%s+$", ""), "\n", "\n  ")
		local line = `- {M.label(q)}: {body}`
		if q.note and q.note ~= "" then
			line ..= `\n  Comment: {string.gsub(q.note, "\n", "\n  ")}`
		end
		table.insert(lines, line)
	end
	local block = `{M.HEADER}\n{table.concat(lines, "\n")}`
	return if string.find(text, "%S") then `{text}\n\n{block}` else block
end

local function same_location(a: any, b: any): boolean
	for _, field in { "msg_id", "node_key", "key_occurrence", "start_byte", "end_byte" } do
		if a[field] ~= b[field] then return false end
	end
	if a.node_text == b.node_text then return a.occurrence == b.occurrence end
	-- Streaming may extend this stable block without changing its selected prefix.
	return a.node_key ~= nil and a.key_occurrence ~= nil and type(a.end_byte) == "number"
		and type(a.node_text) == "string" and type(b.node_text) == "string"
		and string.sub(a.node_text, 1, a.end_byte) == string.sub(b.node_text, 1, a.end_byte)
end

function M.same(a: Quote, b: Quote): boolean
	if a.text ~= b.text or a.who ~= b.who or a.from ~= b.from or a.msg_id ~= b.msg_id then
		return false
	end
	local a_segments, b_segments = a.segments or {}, b.segments or {}
	if #a_segments ~= #b_segments then return false end
	for i, segment in a_segments do
		if not same_location(segment, b_segments[i]) then return false end
	end
	local ar, br = a.byte_range, b.byte_range
	if ar or br then return ar ~= nil and br ~= nil and same_location(ar, br) end
	return #a_segments > 0 or a.occurrence == b.occurrence
end

return M
