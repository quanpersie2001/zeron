
local M = {}

local MOST = 64
local CUT = 2000
local KEEP_CHATS = 8
local KEEP_REPLIES = 256

local KEEP_MESSAGES = 1024

type Entry = { sig: string, cmds: { string }, key: string }
type Own = { sig: string, cmds: { string } }
type Chat = {
	replies: { [string]: Entry },
	hint: { [string]: number },
	own: { [string]: Own },
	own_order: { string },
	reply_order: { string },
}

local kept: { [string]: Chat } = {}
local order: { string } = {}

local function command_of(t: any): string?
	if type(t) ~= "table" or t.kind ~= "exec" or t.verb == "Used" then
		return nil
	end
	local text = if type(t.call) == "string" and t.call ~= "" then t.call else t.target
	if type(text) ~= "string" or not string.find(text, "cd", 1, true) then
		return nil
	end
	return if #text > CUT then string.sub(text, 1, CUT) else text
end

local function from_blocks(blocks: any, into: { string }): number
	local tools = 0
	for _, b in blocks or {} do
		if type(b) == "table" then
			for _, t in b.tools or {} do
				tools += 1
				local c = command_of(t)
				if c then
					table.insert(into, c)
				end
			end
			if b.blocks then
				tools += from_blocks(b.blocks, into)
			end
		end
	end
	return tools
end

function M.reply_blocks(id: string): any
	local ok, list = pcall(ui.call_sync, "chat.reply_blocks", id)
	return if ok and type(list) == "table" then list else nil
end

local function sig_of(m: any): string
	if type(m.runs) == "table" and m.blocks == nil and m.tools == nil then
		local last = m.runs[#m.runs]
		return `r:{#m.runs}:{if last then last.sum else ""}`
	end
	local blocks = if type(m.blocks) == "table" then #m.blocks else 0
	local tools = if type(m.tools) == "table" then #m.tools else 0
	return `{blocks}:{tools}:{if m.streaming then "w" else "s"}`
end

local function of_message(held: Chat, m: any): { string }
	if type(m) ~= "table" or m.role ~= "assistant" or type(m.id) ~= "string" then
		return {}
	end
	local sig = sig_of(m)
	local own = held.own[m.id]
	if own and own.sig == sig then
		return own.cmds
	end
	local cmds: { string } = {}
	if type(m.runs) == "table" and m.blocks == nil and m.tools == nil then
		local list = M.reply_blocks(m.id)
		if list then
			from_blocks(list, cmds)
		end
	elseif type(m.tools) == "table" then
		for _, t in m.tools do
			local c = command_of(t)
			if c then
				table.insert(cmds, c)
			end
		end
	else
		from_blocks(m.blocks, cmds)
	end
	if not own then
		table.insert(held.own_order, m.id)
		if #held.own_order > KEEP_MESSAGES then held.own[table.remove(held.own_order, 1) :: string] = nil end
	end
	held.own[m.id] = { sig = sig, cmds = cmds }
	return cmds
end

local function key_of(cmds: { string }): string
	local a, b = 7, 5381
	for _, c in cmds do
		for i = 1, #c do
			local byte = string.byte(c, i)
			a = (a * 31 + byte) % 4294967296
			b = (b * 131 + byte) % 4294967296
		end
		a = (a * 31 + 10) % 4294967296
		b = (b * 131 + 10) % 4294967296
	end
	return string.format("%d:%08x%08x", #cmds, a, b)
end
M.key_of = key_of

local function chat_of(id: string): Chat
	local c = kept[id]
	if c then
		return c
	end
	if #order >= KEEP_CHATS then
		kept[table.remove(order, 1) :: string] = nil
	end
	c = { replies = {}, hint = {}, own = {}, own_order = {}, reply_order = {} }
	kept[id] = c
	table.insert(order, id)
	return c
end

local function find(chat: Chat, messages: { any }, reply: string): number?
	local h = chat.hint[reply]
	local at = if h then messages[h] else nil
	if at and at.id == reply then
		return h
	end
	for i = #messages, 1, -1 do
		local m = messages[i]
		if m.id == reply then
			chat.hint[reply] = i
			return i
		end
	end
	return nil
end

function M.cmds(chat: string, messages: { any }, reply: string): ({ string }, string)
	local held = chat_of(chat)
	local i = find(held, messages, reply)
	if not i then
		return {}, ""
	end
	local m = messages[i]
	local sig = `{i}:{sig_of(m)}`
	local entry = held.replies[reply]
	if entry and entry.sig == sig then
		return entry.cmds, entry.key
	end
	local chunks, count = {}, 0
	for n = i, 1, -1 do
		local message = messages[n]
		local prior = if n < i then held.replies[message.id] else nil
		local prefix = prior and not message.streaming and prior.sig == `{n}:{sig_of(message)}`
		local commands = if prefix then prior.cmds else of_message(held, message)
		table.insert(chunks, commands)
		count += #commands
		if prefix or count >= MOST then break end
	end
	local cmds: { string } = {}
	local skip = math.max(0, count - MOST)
	for n = #chunks, 1, -1 do
		for _, command in chunks[n] do
			if skip > 0 then skip -= 1 else table.insert(cmds, command) end
		end
	end
	if not entry then
		table.insert(held.reply_order, reply)
		if #held.reply_order > KEEP_REPLIES then
			local old = table.remove(held.reply_order, 1) :: string
			held.replies[old], held.hint[old] = nil, nil
		end
	end
	local key = key_of(cmds)
	if entry and entry.key == key then
		entry.sig = sig
		return entry.cmds, entry.key
	end
	held.replies[reply] = { sig = sig, cmds = cmds, key = key }
	return cmds, key
end

function M.clear()
	table.clear(kept)
	table.clear(order)
end

return M
