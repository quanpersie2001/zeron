local host = require("@app/screens/settings/host")
local store = require("@app/screens/chat/store")
local writes = require("@account/agent_model_writes")
local toast = require("@ds/toast")

local M = {}

M.legacy = ui.persist("model_favorites", {} :: { [string]: boolean })
M.moved = ui.state("model_favorites_moved", 0)
M.canonical_device = writes.canonical_device

function M.can_write(device: string?): boolean
	return writes.canonical_device(device) ~= "cloud"
end

function M.model_id(harness: string, value: string): string?
	local prefix = `{harness}/`
	return if string.sub(value, 1, #prefix) == prefix then string.sub(value, #prefix + 1) else nil
end

local function valid_id(id: string?): boolean
	return id ~= nil and string.find(id, "%S") ~= nil and #id <= 256 and string.find(id, "%c") == nil
end

local function forget(keys: { [string]: boolean })
	local legacy = M.legacy:peek()
	local kept = nil
	for key in keys do
		if legacy[key] ~= nil then
			kept = kept or table.clone(legacy)
			kept[key] = nil
		end
	end
	if kept then
		M.legacy:set(kept)
		M.moved:set(M.moved:peek() + 1)
	end
end

function M.forget_id(harness: string, id: string, device: string?)
	if writes.canonical_device(device) == "" then
		forget({ [`{harness}/{id}`] = true })
	end
end

local function note_settings(harness: string, device: string?, view: any)
	local into = ui.state(`settings_agent_models_prefs_{harness}`, { state = "idle", device = "" } :: any)
	local now = into:peek()
	if now.view and writes.canonical_device(now.device) == writes.canonical_device(device) then
		local updated = table.clone(now)
		updated.state = "ready"
		updated.view = view
		into:set(updated)
	end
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

local moving: { [string]: boolean } = {}

local function save(harness: string, ids: { string }, on: boolean, device: string?, migrating: boolean)
	local target = writes.canonical_device(device)
	local function failed(v: any?)
		if migrating then
			moving[harness] = nil
		else
			report_error(v)
		end
	end
	writes.save(harness, device, {
		build = function()
			local changes = {}
			for _, id in ids do
				table.insert(changes, { id = id, favorite = on })
			end
			return { favorite = changes }
		end,
		run = function(patch)
			return host.call("settings.engine", {
				method = "SetAgentModels",
				params = { harness = harness, patch = patch, targetDeviceId = if target ~= "" then target else nil },
			})
		end,
		success = function(v: any)
			if type(v) ~= "table" or v.ok ~= true or type(v.view) ~= "table" then
				failed(v)
				return
			end
			local saved = {}
			for _, id in ids do
				-- A migration must never discard a star the engine didn't confirm.
				if not migrating or (type(v.view.favorites) == "table" and table.find(v.view.favorites, id)) then
					saved[`{harness}/{id}`] = on
				end
			end
			if target == "" then
				forget(saved)
			end
			writes.apply_catalog(harness, device, "favorite", saved)
			note_settings(harness, device, v.view)
			if migrating then
				moving[harness] = nil
			end
		end,
		failure = function()
			failed()
			return nil
		end,
	})
end

function M.set(harness: string, id: string, on: boolean, device: string?): boolean
	if not M.can_write(device) or not valid_id(id) then
		return false
	end
	save(harness, { id }, on, device, false)
	return true
end

function M.move(catalog: store.Catalog)
	local legacy = M.legacy:peek()
	if catalog.state ~= "ready" or catalog.device ~= nil or next(legacy) == nil then
		return
	end
	local known = {}
	for _, h in catalog.harnesses do
		known[h.id] = true
	end
	for _, m in catalog.models do
		known[m.harness] = true
	end
	local by_harness: { [string]: { string } } = {}
	local stale = {}
	for value, starred in legacy do
		if type(value) ~= "string" then
			continue
		end
		local harness, id = string.match(value, "^([^/]+)/(.+)$")
		if starred ~= true or not harness or not valid_id(id) then
			stale[value] = true
		elseif known[harness] and not moving[harness] then
			local ids = by_harness[harness] or {}
			by_harness[harness] = ids
			table.insert(ids, id)
		end
	end
	forget(stale)
	for harness, ids in by_harness do
		moving[harness] = true
		if writes.running(harness, nil) then
			-- Re-read after pending unstars, rather than replaying an old snapshot.
			writes.after_empty(harness, nil, function()
				moving[harness] = nil
				M.move(store.catalog:peek())
			end)
		else
			table.sort(ids)
			save(harness, ids, true, nil, true)
		end
	end
end

return M
