local host = require("@app/screens/settings/host")
local store = require("@app/screens/chat/store")
local writes = require("@account/agent_model_writes")

local M = {}

M.hidden = ui.persist("model_hidden", {} :: { [string]: boolean })
M.moved = ui.state("model_hidden_moved", 0)

local function hides(m: any): boolean
	return m.hidden == true and m.custom ~= true
end

function M.is(value: string?, models: { any }?): boolean
	if value == nil then
		return false
	end
	for _, m in models or (store.catalog:get() :: any).models do
		if m.value == value then
			return hides(m)
		end
	end
	return false
end

function M.visible(models: { any }, keep: string?): { any }
	local totals: { [string]: number } = {}
	local hidden_in: { [string]: number } = {}
	local any_hidden = false
	for _, m in models do
		local h = m.harness or ""
		totals[h] = (totals[h] or 0) + 1
		if hides(m) then
			any_hidden = true
			hidden_in[h] = (hidden_in[h] or 0) + 1
		end
	end
	if not any_hidden then
		return models
	end
	local out: { any } = {}
	for _, m in models do
		local h = m.harness or ""
		local all_hidden = (totals[h] or 0) > 0 and (hidden_in[h] or 0) == totals[h]
		if all_hidden or not hides(m) or m.value == keep then
			table.insert(out, m)
		end
	end
	return out
end

local function model_id(harness: string, value: string): string?
	local prefix = `{harness}/`
	return if string.sub(value, 1, #prefix) == prefix then string.sub(value, #prefix + 1) else nil
end

function M.to_move(harness: string, models: { any }, legacy: { [string]: boolean }): ({ string }, { string })
	local keys: { string } = {}
	local add: { string } = {}
	local listed: { [string]: any } = {}
	for _, m in models do
		if m.harness == harness then
			listed[m.value] = m
		end
	end
	local visible, keep = 0, nil
	for _, m in models do
		if m.harness == harness and not hides(m) and not legacy[m.value] then
			visible += 1
		end
	end
	if visible == 0 then
		for _, flag in { "user_default", "default", "harness" } do
			for _, m in models do
				if m.harness == harness and m[flag] and not hides(m) then
					keep = m
					break
				end
			end
			if keep then
				break
			end
		end
	end
	for value, hidden in legacy do
		local id = model_id(harness, value)
		if hidden == true and id then
			table.insert(keys, value)
			local m = listed[value]
			if not (m and (m == keep or m.custom or m.user_default or hides(m))) then
				table.insert(add, id)
			end
		end
	end
	table.sort(add)
	return keys, add
end

local moving: { [string]: boolean } = {}
local blocked: { [string]: number } = {}

local function forget(keys: { string }): boolean
	local now = table.clone(M.hidden:peek())
	local changed = false
	for _, key in keys do
		if now[key] == true then
			now[key] = nil
			changed = true
		end
	end
	if changed then
		M.hidden:set(now)
		M.moved:set(M.moved:peek() + 1)
	end
	return changed
end

function M.apply_catalog(harness: string, id: string, on: boolean, device: string?)
	local catalog = store.catalog:peek() :: any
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
		if type(row) == "table" and row.harness == harness and model_id(harness, row.value or "") == id then
			copy = table.clone(row)
			copy.hidden = if on then true else nil
			changed = true
		end
		table.insert(models, copy)
	end
	if changed then
		local next = table.clone(catalog)
		next.models = models
		store.catalog:set(next)
	end
end

function M.forget_id(harness: string, id: string, device: string?)
	if writes.canonical_device(device) ~= "" then
		return
	end
	local key = `{harness}/{id}`
	if M.hidden:peek()[key] == true then
		forget({ key })
	end
end

local function is_blocked(harness: string): boolean
	local epoch = blocked[harness]
	if epoch == nil then
		return false
	end
	if writes.epoch(harness, nil) == epoch then
		return true
	end
	blocked[harness] = nil
	return false
end

local function failure_drop(errors: { any }, ids: { string }, harness: string): ({ string }, boolean)
	local drop: { string } = {}
	local block = #errors == 0
	for _, e in errors do
		if type(e) ~= "table" then
			block = true
			continue
		end
		local known = type(e.id) == "string" and table.find(ids, e.id) ~= nil
		if e.field == "hidden" and known then
			table.insert(drop, `{harness}/{e.id}`)
		elseif e.field == "default" and e.code == "hidden" and known then
			table.insert(drop, `{harness}/{e.id}`)
		elseif e.field == "file" or (e.field == "hidden" and e.code == "too_many") then
			block = true
		else
			block = true
		end
	end
	return drop, block
end

function M.move(catalog: any)
	if catalog.state ~= "ready" or catalog.device ~= nil then
		return
	end
	local legacy = M.hidden:peek()
	if next(legacy) == nil then
		return
	end
	local harnesses: { [string]: boolean } = {}
	for _, m in catalog.models do
		harnesses[m.harness] = true
	end
	for harness in harnesses do
		local keys = M.to_move(harness, catalog.models, legacy)
		if #keys == 0 or moving[harness] or is_blocked(harness) then
			continue
		end
		moving[harness] = true
		local built_keys: { string } = {}
		local built_ids: { string } = {}
		writes.save(harness, nil, {
			build = function(): { [string]: any }?
				built_keys = {}
				built_ids = {}
				local current = M.hidden:peek()
				local latest = store.catalog:peek() :: any
				if type(latest) ~= "table" or latest.state ~= "ready" or latest.device ~= nil then
					return nil
				end
				local now_keys, now_add = M.to_move(harness, latest.models, current)
				for _, key in now_keys do
					if current[key] == true then
						table.insert(built_keys, key)
					end
				end
				for _, id in now_add do
					if current[`{harness}/{id}`] == true then
						table.insert(built_ids, id)
					end
				end
				if #built_keys == 0 or #built_ids == 0 then
					return nil
				end
				table.sort(built_ids)
				return { hidden = { add = built_ids } }
			end,
			skip = function()
				if #built_keys > 0 and #built_ids == 0 then
					forget(built_keys)
				end
				moving[harness] = nil
			end,
			run = function(patch: { [string]: any }): any
				return host.call("settings.engine", { method = "SetAgentModels", params = { harness = harness, patch = patch } })
			end,
			success = function(v: any)
				local sent_keys = table.clone(built_keys)
				local sent_ids = table.clone(built_ids)
				if type(v) == "table" and v.ok == true and type(v.view) == "table" then
					forget(sent_keys)
					moving[harness] = nil
					return
				end
				local errors = if type(v) == "table" and type(v.errors) == "table" then v.errors else {}
				local drop, block = failure_drop(errors, sent_ids, harness)
				if #drop > 0 then
					forget(drop)
				end
				moving[harness] = nil
				if block then
					blocked[harness] = writes.epoch(harness, nil)
				elseif #drop > 0 then
					M.move(catalog)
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
