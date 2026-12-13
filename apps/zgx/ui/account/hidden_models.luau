local host = require("@app/screens/settings/host")
local store = require("@app/screens/chat/store")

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
	for value in legacy do
		local id = model_id(harness, value)
		if id and id ~= "" then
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
		local keys, add = M.to_move(harness, catalog.models, legacy)
		if #keys == 0 or moving[harness] then
			continue
		end
		local function forget()
			moving[harness] = nil
			local now = table.clone(M.hidden:peek())
			for _, k in keys do
				now[k] = nil
			end
			M.hidden:set(now)
			M.moved:set(M.moved:peek() + 1)
		end
		if #add == 0 then
			forget()
			continue
		end
		moving[harness] = true
		local function send(ids: { string })
			host.call("settings.engine", { method = "SetAgentModels", params = { harness = harness, patch = { hidden = { add = ids } } } }):after(function(v: any)
				if type(v) == "table" and v.ok == true then
					forget()
					return
				end
				local errors = if type(v) == "table" and type(v.errors) == "table" then v.errors else {}
				local default, lasting = nil, false
				for _, e in errors do
					if type(e) ~= "table" or e.field == "file" then
						continue
					end
					if e.field == "default" and e.code == "hidden" and table.find(ids, e.id) then
						default = e.id
					else
						lasting = true
					end
				end
				if default and not lasting then
					local rest = table.clone(ids)
					table.remove(rest, table.find(rest, default) :: number)
					if #rest > 0 then
						send(rest)
						return
					end
				end
				if default or lasting then
					forget()
				else
					moving[harness] = nil
				end
			end, function()
				moving[harness] = nil
			end)
		end
		send(add)
	end
end

return M
