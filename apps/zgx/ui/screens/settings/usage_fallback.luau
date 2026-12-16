local host = require("@app/screens/settings/host")
local ds = require("@ds")
local search = require("@app/screens/settings/search")
local hidden_models = require("@account/hidden_models")
local usage = require("@account/usage_fallback")
local toast = require("@ds/toast")

local M = {}

type Context = {
	shown_device: () -> string?,
	device_name: () -> string,
	engine_params: (params: { [string]: any }) -> { [string]: any },
	agents: () -> { any },
}

local pref = ui.state("settings_usage_fallback_pref", { state = "idle", device = "", fallback = nil, file = nil } :: any)
local model_rows = ui.state("settings_usage_fallback_models", { state = "idle", device = "", key = "", rows = {} } :: any)
local choice = ui.state("settings_usage_fallback_choice", "")
local dirty = ui.state("settings_usage_fallback_dirty", false)
local saving = ui.state("settings_usage_fallback_saving", false)
local pref_requests = 0
local model_requests = 0

local function device_key(device: string?): string
	return device or ""
end

local function value_of(fallback: any): string
	return usage.fallback_value(fallback) or ""
end

local function split_value(value: string): (string?, string?)
	return string.match(value, "^([^/]+)/(.+)$")
end

local function file_description(file: any): string?
	if file == "newer" then
		return ui.t("settings.providers.models.file_newer"):get()
	elseif file == "unreadable" then
		return ui.t("settings.providers.models.file_unreadable"):get()
	elseif file == "reset" then
		return ui.t("settings.providers.models.file_reset"):get()
	end
	return nil
end

local function answer_models(answer: any): { any }
	if type(answer) ~= "table" then
		return {}
	end
	if type(answer.models) == "table" then
		return answer.models
	end
	if answer[1] ~= nil then
		return answer
	end
	return {}
end

local function load(c: Context)
	local device = device_key(c.shown_device())
	local now = pref:peek()
	if now.device == device and now.state ~= "idle" then
		return
	end
	model_requests += 1
	model_rows:set({ state = "idle", device = device, key = "", rows = {} })
	choice:set("")
	pref_requests += 1
	local request = pref_requests
	pref:set({ state = "loading", device = device, fallback = nil, file = nil })
	host.call("settings.engine", { method = "GetUsageFallback", params = c.engine_params({}) }):after(function(answer: any)
		if request ~= pref_requests then
			return
		end
		if type(answer) ~= "table" then
			pref:set({ state = "error", device = device, fallback = nil, file = nil })
			return
		end
		pref:set({ state = "ready", device = device, fallback = answer.usageFallback, file = answer.file })
		if not dirty:peek() then
			choice:set(value_of(answer.usageFallback))
		end
	end, function(err: any)
		if request ~= pref_requests then
			return
		end
		local word = if type(err) == "table" then err.message else err
		pref:set({ state = if word == "outdated" then "outdated" else "error", device = device, fallback = nil, file = nil })
	end)
end

local function load_models(c: Context)
	local device = device_key(c.shown_device())
	local list = c.agents()
	local ids = {}
	for _, a in list do
		table.insert(ids, a.id)
	end
	table.sort(ids)
	local key = table.concat(ids, ",")
	local now = model_rows:peek()
	if now.device == device and now.key == key and (now.state == "ready" or now.state == "loading") then
		return
	end
	model_requests += 1
	local request = model_requests
	model_rows:set({ state = "loading", device = device, key = key, rows = {} })
	local out: { any } = {}
	local function finish()
		if request ~= model_requests or device_key(c.shown_device()) ~= device then
			return
		end
		model_rows:set({ state = "ready", device = device, key = key, rows = out })
	end
	local function step(i: number)
		if request ~= model_requests or device_key(c.shown_device()) ~= device then
			return
		end
		local a = list[i]
		if a == nil then
			finish()
			return
		end
		host.call("settings.engine", { method = "ListModels", params = c.engine_params({ harness = a.id, withPrefs = true }) }):after(function(answer: any)
			if request ~= model_requests or device_key(c.shown_device()) ~= device then
				return
			end
			local hidden: { [string]: boolean } = {}
			if type(answer) == "table" and type(answer.hidden) == "table" then
				for _, id in answer.hidden do
					hidden[id] = true
				end
			end
			local rows = {}
			for _, m in answer_models(answer) do
				if type(m) == "table" and type(m.id) == "string" and m.id ~= "" then
					table.insert(rows, {
						value = `{a.id}/{m.id}`,
						label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id,
						description = m.description,
						group = a.name,
						mark = a.mark,
						harness = a.id,
						hidden = hidden[m.id] == true,
					})
				end
			end
			for _, row in hidden_models.visible(rows) do
				table.insert(out, row)
			end
			step(i + 1)
		end, function()
			step(i + 1)
		end)
	end
	step(1)
end

local function save(c: Context, value: string)
	local device = device_key(c.shown_device())
	dirty:set(true)
	choice:set(value)
	saving:set(true)
	local fallback = nil
	if value ~= "" then
		local harness, model = split_value(value)
		if harness and model then
			fallback = { harness = harness, model = model }
		end
	end
	host.call("settings.engine", {
		method = "SetUsageFallback",
		params = c.engine_params({ fallback = if fallback then fallback else ui.null }),
	}):after(function(answer: any)
		saving:set(false)
		dirty:set(false)
		if device_key(c.shown_device()) ~= device then
			return
		end
		if type(answer) == "table" and answer.ok == true and type(answer.view) == "table" then
			pref:set({
				state = "ready",
				device = device,
				fallback = answer.view.usageFallback,
				file = answer.view.file,
			})
			if device_key(c.shown_device()) == device then
				choice:set(value_of(answer.view.usageFallback))
			end
		else
			toast.show { title = ui.t("settings.providers.usage_fallback.couldnt_save"):get(), tone = "danger" }
		end
	end, function(err: any)
		saving:set(false)
		dirty:set(false)
		local message = if type(err) == "table" then err.message else nil
		toast.show { title = ui.t("settings.providers.usage_fallback.couldnt_save"):get(), body = message, tone = "danger" }
	end)
end

function M.view(c: Context): Node
	ui.effect(function()
		load(c)
	end)
	ui.effect(function()
		local now = pref:get()
		if not dirty:get() and now.state == "ready" and now.device == device_key(c.shown_device()) then
			choice:set(value_of(now.fallback))
		end
	end)
	local function options(): { any }
		local out = { { value = "", label = ui.t("settings.providers.usage_fallback.off"):get() } }
		local rows = model_rows:get()
		if rows.device == device_key(c.shown_device()) and rows.state == "loading" then
			table.insert(out, { value = false, label = ui.t("settings.providers.usage_fallback.loading"):get(), disabled = true })
		elseif rows.device == device_key(c.shown_device()) and rows.state == "ready" then
			for _, row in rows.rows do
				table.insert(out, row)
			end
		end
		local current = choice:get()
		if current ~= "" then
			local found = false
			for _, row in out do
				if row.value == current then
					found = true
					break
				end
			end
			if not found then
				table.insert(out, {
					value = current,
					label = current,
					group = ui.t("settings.providers.usage_fallback.unavailable_group"):get(),
					description = ui.t("settings.providers.usage_fallback.unavailable"):get(),
					disabled = true,
				})
			end
		end
		return out
	end
	local function state(): string
		local now = pref:get()
		return if now.device == device_key(c.shown_device()) then now.state else "loading"
	end
	return search.anchor(
		"usage_fallback",
		ds.Settings.Section {
			title = ui.t("settings.providers.usage_fallback.label"),
			description = ui.t("settings.providers.usage_fallback.description"),
			ds.Settings.Group {
				ds.Settings.Row {
					label = ui.t("settings.providers.usage_fallback.row_label"),
					description = function(): string
						local now = pref:get()
						local file = file_description(now.file)
						if file then
							return file
						elseif state() == "outdated" then
							return ui.t("settings.providers.usage_fallback.outdated", { device = c.device_name() }):get()
						elseif state() == "error" then
							return ui.t("settings.providers.usage_fallback.couldnt_load"):get()
						end
						return ui.t("settings.providers.usage_fallback.row_description"):get()
					end,
					control = ds.Select {
						value = choice,
						options = options,
						on_open = function()
							load_models(c)
						end,
						name = ui.t("settings.providers.usage_fallback.row_label"),
						size = "sm",
						w = 260,
						disabled = function(): boolean
							return saving:get() or state() ~= "ready"
						end,
						on_change = function(value: any)
							if type(value) == "string" then
								save(c, value)
							end
						end,
					},
				},
			},
		}
	)
end

return M
