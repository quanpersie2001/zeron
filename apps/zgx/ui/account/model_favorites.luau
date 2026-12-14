local host = require("@app/screens/settings/host")
local writes = require("@account/agent_model_writes")
local toast = require("@ds/toast")

local M = {}

M.legacy = ui.persist("model_favorites", {} :: { [string]: boolean })
M.moved = ui.state("model_favorites_moved", 0)

function M.canonical_device(device: string?): string
	return writes.canonical_device(device)
end

function M.can_write(device: string?): boolean
	return writes.canonical_device(device) ~= "cloud"
end

function M.model_id(harness: string, value: string): string?
	local prefix = `{harness}/`
	return if string.sub(value, 1, #prefix) == prefix then string.sub(value, #prefix + 1) else nil
end

local function split(value: string): (string?, string?)
	local harness, id = string.match(value, "^([^/]+)/(.+)$")
	return harness, id
end

local function valid_id(id: string?): boolean
	return type(id) == "string" and string.find(id, "%S") ~= nil and #id <= 256 and string.find(id, "%c") == nil
end

local function catalog_state()
	return ui.shared("chat.catalog", { state = "looking", harnesses = {}, models = {} } :: any)
end

local function apply_catalog(harness: string, id: string, on: boolean, device: string?)
	local shared = catalog_state()
	local catalog = shared:peek() :: any
	if type(catalog) ~= "table" or type(catalog.models) ~= "table" then
		return
	end
	if writes.canonical_device(catalog.device) ~= writes.canonical_device(device) then
		return
	end
	local changed = false
	local models = {}
	for _, row in catalog.models do
		local copy = row
		if type(row) == "table" and row.harness == harness and M.model_id(harness, row.value or "") == id then
			copy = table.clone(row)
			copy.favorite = on
			changed = true
		end
		table.insert(models, copy)
	end
	if changed then
		local next = table.clone(catalog)
		next.models = models
		shared:set(next)
	end
end

local function note_settings(harness: string, device: string?, view: any)
	local into = ui.state(`settings_agent_models_prefs_{harness}`, { state = "idle", device = "" } :: any)
	local now = into:peek()
	if type(now) ~= "table" or now.view == nil then
		return
	end
	if writes.canonical_device(now.device) ~= writes.canonical_device(device) then
		return
	end
	local next = table.clone(now)
	next.state = "ready"
	next.view = view
	into:set(next)
end

local function report_error(v: any?)
	local key = "couldnt_save"
	for _, e in if type(v) == "table" and type(v.errors) == "table" then v.errors else {} do
		if type(e) == "table" and e.field == "favorite" and e.code == "too_many" then
			key = "favorite_too_many"
			break
		end
	end
	toast.show { title = ui.t(`settings.providers.models.errors.{key}`):get(), tone = "danger" }
end

function M.set(harness: string, id: string, on: boolean, device: string?)
	if not M.can_write(device) or not valid_id(id) then
		return false
	end
	writes.save(harness, device, {
		build = function(): { [string]: any }?
			return { favorite = { { id = id, favorite = on } } }
		end,
		run = function(patch: { [string]: any }): any
			return host.call("settings.engine", {
				method = "SetAgentModels",
				params = writes.targeted({ harness = harness, patch = patch }, device),
			})
		end,
		success = function(v: any)
			if type(v) == "table" and v.ok == true and type(v.view) == "table" then
				M.forget_id(harness, id, device)
				apply_catalog(harness, id, on, device)
				note_settings(harness, device, v.view)
			else
				report_error(v)
			end
		end,
		failure = function()
			report_error()
			return nil
		end,
	})
	return true
end

local moving: { [string]: boolean } = {}
local waiting: { [string]: boolean } = {}

local function forget(keys: { string })
	local now = table.clone(M.legacy:peek())
	for _, key in keys do
		now[key] = nil
	end
	M.legacy:set(now)
	M.moved:set(M.moved:peek() + 1)
end

function M.forget_id(harness: string, id: string, device: string?)
	if writes.canonical_device(device) ~= "" then
		return
	end
	local key = `{harness}/{id}`
	if M.legacy:peek()[key] ~= nil then
		forget({ key })
	end
end

function M.move(catalog: any)
	if type(catalog) ~= "table" or catalog.state ~= "ready" or catalog.device ~= nil then
		return
	end
	local legacy = M.legacy:peek()
	if next(legacy) == nil then
		return
	end
	local known: { [string]: boolean } = {}
	for _, h in catalog.harnesses or {} do
		if type(h) == "table" and type(h.id) == "string" then
			known[h.id] = true
		end
	end
	for _, m in catalog.models or {} do
		if type(m) == "table" and type(m.harness) == "string" then
			known[m.harness] = true
		end
	end
	local by_harness: { [string]: { string } } = {}
	local stale: { string } = {}
	for value, starred in legacy do
		if starred == true and type(value) == "string" then
			local harness, id = split(value)
			if harness and valid_id(id) and known[harness] then
				local keys = by_harness[harness] or {}
				by_harness[harness] = keys
				table.insert(keys, value)
			elseif not (harness and valid_id(id)) then
				table.insert(stale, value)
			end
		elseif type(value) == "string" then
			table.insert(stale, value)
		end
	end
	if #stale > 0 then
		forget(stale)
	end
	for harness, keys in by_harness do
		if moving[harness] then
			continue
		end
		if writes.running(harness, nil) then
			if not waiting[harness] then
				waiting[harness] = true
				writes.after_empty(harness, nil, function()
					waiting[harness] = nil
					M.move(catalog_state():peek())
				end)
			end
			continue
		end
		table.sort(keys)
		moving[harness] = true
		local written: { string } = {}
		writes.save(harness, nil, {
			build = function(): { [string]: any }?
				local patch = {}
				local current = M.legacy:peek()
				for _, key in keys do
					if current[key] == true then
						local _, id = split(key)
						if id then
							table.insert(written, id)
							table.insert(patch, { id = id, favorite = true })
						end
					end
				end
				if #patch == 0 then
					return nil
				end
				return { favorite = patch }
			end,
			skip = function()
				moving[harness] = nil
			end,
			run = function(patch: { [string]: any }): any
				return host.call("settings.engine", { method = "SetAgentModels", params = { harness = harness, patch = patch } })
			end,
			success = function(v: any)
				moving[harness] = nil
				if type(v) == "table" and v.ok == true then
					for _, id in written do
						apply_catalog(harness, id, true, nil)
					end
					if type(v.view) == "table" then
						note_settings(harness, nil, v.view)
					end
					forget(keys)
					return
				end
				local file = false
				for _, e in if type(v) == "table" and type(v.errors) == "table" then v.errors else {} do
					if type(e) == "table" and e.field == "file" then
						file = true
						break
					end
				end
				if not file then
					forget(keys)
				end
			end,
			failure = function()
				moving[harness] = nil
				return nil
			end,
		})
	end
end

return M
