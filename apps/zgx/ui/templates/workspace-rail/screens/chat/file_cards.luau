local ds = require("@ds")
local FileCard = require("@ds/file_card")
local FileLinks = require("@app/screens/chat/file_links")
local sessions = require("@account/sessions")
local files = require("@app/screens/files/api")

local MAX_CELLS = 512
local cells: { [string]: State<FileCard.File | false | nil> } = {}
local cell_seq = 0
local readers: { [string]: number } = {}
local function cell_of(key: string): State<FileCard.File | false | nil>
	local cell = cells[key]
	if not cell then
		if cell_seq >= MAX_CELLS then
			for old, candidate in cells do
				if (readers[old] or 0) == 0 then
					cell, cells[old] = candidate, nil
					break
				end
			end
		end
		-- A live reader owns its state. Grow only when every cached cell is
		-- in use; after those readers leave, the same slots can be recycled.
		if not cell then
			cell_seq += 1
			cell = ui.state(`file_card_cell_{cell_seq}`, nil :: FileCard.File | false | nil)
		end
		cell:set(nil)
		cells[key] = cell
	end
	return cell
end
local asking: { [string]: boolean } = {}
type Batch = {
	where: files.Target,
	scope: string,
	paths: { string },
	outside: { [string]: boolean },
	seen: { [string]: boolean },
}
local pending_batches: { [string]: Batch } = {}
local flush_signal = ui.state("file_cards_flush_signal", 0)
-- (A path not listed is asked again after a while: an agent may write it after naming it.)
local missed: { [string]: number } = {}
local STALE_MS = 30000

local function base_name(path: string): string
	return string.match(path, "([^/]+)$") or path
end

local function write_cell(key: string, f: FileCard.File | false)
	if cells[key] == nil then return end
	if f == false then
		missed[key] = ui.now()
	else
		missed[key] = nil
	end
	local cell = cell_of(key)
	local cur = cell:peek()
	if f == false then
		if cur ~= false then
			cell:set(false)
		end
	elseif cur == nil or cur == false or cur.path ~= f.path or cur.size ~= f.size or cur.name ~= f.name or cur.outside ~= f.outside then
		cell:set(f)
	end
end

local function legacy_probe(where: files.Target, scope: string, path: string, outside: boolean)
	local key = `{scope}\0{path}`
	if outside then
		files.read_host(where, path):after(function(r: any)
			asking[key] = nil
			local file = type(r) == "table" and r.readonly ~= "notRegularFile"
			write_cell(key, if file then { path = path, name = base_name(path), size = r.size, outside = true } else false)
		end, function()
			asking[key] = nil
			write_cell(key, false)
		end)
		return
	end
	local dir = string.match(path, "^(.*)/[^/]+$") or ""
	files.list(where, dir):after(function(listing: any)
		asking[key] = nil
		local entries = if type(listing) == "table" then listing.entries else nil
		for _, e in entries or {} do
			if not e.dir and e.path == path then
				write_cell(key, { path = e.path, name = e.name or base_name(e.path), size = e.size })
				return
			end
		end
		write_cell(key, false)
	end, function()
		asking[key] = nil
		write_cell(key, false)
	end)
end

local function flush_batches()
	local batches = pending_batches
	pending_batches = {}
	for _, batch in batches do
		local paths = batch.paths
		local scope = batch.scope
		local where = batch.where
		local outside = batch.outside
		ui.call("files.metadata", { target = where, paths = paths }):after(function(entries: any)
			if type(entries) ~= "table" then
				for _, path in paths do
					legacy_probe(where, scope, path, outside[path] == true)
				end
				return
			end
			ui.batch(function()
				for i, path in paths do
					local key = `{scope}\0{path}`
					asking[key] = nil
					local entry = entries[i]
					if type(entry) == "table" and entry.kind == "file" then
						write_cell(key, {
							path = path,
							name = base_name(path),
							size = entry.size,
							outside = if outside[path] then true else nil,
						})
					else
						write_cell(key, false)
					end
				end
			end)
		end, function()
			for _, path in paths do
				legacy_probe(where, scope, path, outside[path] == true)
			end
		end)
	end
end

ui.effect(function()
	if flush_signal:get() == 0 or next(pending_batches) == nil then
		return
	end
	ui.after(0, flush_batches)
end)

local function enqueue_probe(where: files.Target, scope: string, path: string, outside: boolean)
	local key = `{scope}\0{path}`
	if asking[key] then
		return
	end
	asking[key] = true
	local batch = pending_batches[scope]
	if not batch then
		batch = { where = where, scope = scope, paths = {}, outside = {}, seen = {} }
		pending_batches[scope] = batch
	end
	if not batch.seen[path] then
		batch.seen[path] = true
		batch.outside[path] = outside
		table.insert(batch.paths, path)
	end
	flush_signal:set(flush_signal:peek() + 1)
end

local M = {}

local function make(session: () -> any?, shows: ((chat: string, path: string) -> boolean)?): FileCard.Files
	local function place(target: string): (files.Target?, string, string, boolean)
		local s = session()
		local cwd = if s then s.cwd else nil
		local r = if s and cwd then FileLinks.resolve(target, cwd) else nil
		if not (s and cwd and r) then
			return nil, "", "", false
		end
		return { chat = s.id, device = s.device, root = cwd }, r.path, `{s.id}\0{cwd}`, r.outside == true
	end
	local function look(where: files.Target, scope: string, path: string, outside: boolean)
		enqueue_probe(where, scope, path, outside)
	end
	return {
		find = function(target: string): FileCard.File | false | nil
			local where, path, scope, outside = place(target)
			if not where then
				return false
			end
			local key = `{scope}\0{path}`
			local cell = cell_of(key)
			readers[key] = (readers[key] or 0) + 1
			ui.on_cleanup(function()
				local n = (readers[key] or 1) - 1
				readers[key] = if n > 0 then n else nil
			end)
			local f = cell:get()
			if f == nil or (f == false and ui.now() - (missed[key] or 0) > STALE_MS) then
				look(where, scope, path, outside)
			end
			return f
		end,
		check = function(target: string)
			local where, path, scope, outside = place(target)
			if where then
				look(where, scope, path, outside)
			end
		end,
		read = function(target: string): any
			local where, path, _, outside = place(target)
			if not where then
				return {
					after = function(_self: any, _ok: any, err: (any) -> ())
						err("not in the chat's folder")
					end,
				}
			end
			return if outside then files.read_host(where, path) else files.read(where, path)
		end,
		reveal = function(target: string)
			local where, path, _, outside = place(target)
			if not where or outside then
				return
			end
			files.reveal(where, path, if outside then true else nil):after(function() end, function()
				ds.toast.show { title = ui.t("files.workspace.not_revealed", { name = base_name(path), platform = ds.Locale.platform() }), tone = "danger" }
			end)
		end,
		browse = function(target: string)
			local where, path, _, outside = place(target)
			if not where then
				return
			end
			files.open_external(where, path, if outside then true else nil):after(function() end, function()
				ds.toast.show { title = ui.t("files.workspace.not_opened", { name = base_name(path) }), tone = "danger" }
			end)
		end,
		shown = function(target: string): boolean
			local where, path = place(target)
			return where ~= nil and shows ~= nil and shows(where.chat :: string, path)
		end,
		root = function(): string?
			local s = session()
			return if s then s.cwd else nil
		end,
		whole = function(target: string): string?
			local where, path, _, outside = place(target)
			if not where then
				return nil
			end
			if outside then
				return path
			end
			local s = session()
			local root = if s then s.cwd else nil
			if not root or not (s.device == nil or s.device == sessions.now:peek().here) then
				return nil
			end
			return (string.gsub(root, "[\/]+$", "")) .. "/" .. path
		end,
		here = function(): boolean
			local s = session()
			return s ~= nil and (s.device == nil or s.device == sessions.now:peek().here)
		end,
	}
end


function M.for_chat(chat: () -> string?, shows: ((chat: string, path: string) -> boolean)?): FileCard.Files
	return make(function(): any?
		local id = chat()
		if not id then
			return nil
		end
		for _, c in sessions.now:peek().chats or {} do
			if c.id == id then
				return c
			end
		end
		return nil
	end, shows)
end

return setmetatable(M, {
	__call = function(_, session: () -> any?, shows: ((chat: string, path: string) -> boolean)?): FileCard.Files
		return make(session, shows)
	end,
})
