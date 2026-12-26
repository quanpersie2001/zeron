local host = require("@app/screens/settings/host")
local store = require("@app/screens/chat/store")
local writes = require("@account/agent_model_writes")

local M = {}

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
		if type(row) == "table" and row.harness == harness and row.value == `{harness}/{id}` then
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

return M
