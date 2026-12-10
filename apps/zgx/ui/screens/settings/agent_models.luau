-- Settings → Providers → an agent's Models tab: which of its models the pickers offer on this computer

local ds = require("@ds")
local store = require("@app/screens/chat/store")
local hidden = require("@account/hidden_models")
local sessions = require("@account/sessions")

local M = {}

local function query(id: string): State<string>
	return ui.state(`settings_agent_models_query_{id}`, "")
end

local function listed(id: string): { any }
	local out = {}
	for _, m in (store.catalog:get() :: any).models do
		if type(m) == "table" and m.harness == id then
			table.insert(out, m)
		end
	end
	return out
end

function M.has_models(id: string): boolean
	return #listed(id) > 0
end

function M.on_device(device: string?): boolean
	local shown = (store.catalog:get() :: any).device
	return shown == device or (shown == nil and (device == nil or device == sessions.now:get().here))
end

local function hidden_count(id: string): number
	local n = 0
	for _, m in listed(id) do
		if hidden.is(m.value) then
			n += 1
		end
	end
	return n
end

local function last_visible(id: string, value: string): boolean
	if hidden.is(value) then
		return false
	end
	local n = 0
	for _, m in listed(id) do
		if not hidden.is(m.value) then
			n += 1
		end
	end
	return n == 1
end

local function model_id(value: string): string
	return string.match(value, "^[^/]+/(.+)$") or value
end

local function matches(m: any, q: string): boolean
	local label = string.lower(if type(m.label) == "string" then m.label else "")
	if string.find(label, q, 1, true) then
		return true
	end
	return string.find(string.lower(model_id(if type(m.value) == "string" then m.value else "")), q, 1, true) ~= nil
end

local function quiet(text: any): Node
	return ui.text {
		text,
		literal = true,
		text_size = "$font.size.sm",
		line_height = "$font.line.sm",
		color = "$text.tertiary",
		wrap = true,
	}
end

local function by_value(m: any): string
	return m.value
end

local function model_row(id: string, m: any, now: State<any>): Node
	local value = m.value
	local shown = ui.state(`settings_agent_model_shown_{value}`, not hidden.is(value))
	ui.effect(function()
		shown:set(not hidden.is(value))
	end)
	local switch = ds.Switch {
		value = shown,
		label = ui.t("settings.providers.models.show_in_picker", { name = m.label }),
		on_change = function(on: boolean)
			if not on and last_visible(id, value) then
				shown:set(true)
				return
			end
			hidden.set(value, not on)
		end,
	}
	return ui.div {
		w_full = true,
		opacity = function()
			return if last_visible(id, value) then "$zeron.disabled" else 1
		end,
		disabled = function()
			return last_visible(id, value)
		end,
		ds.Settings.Row {
			label = function(): string
				return now:get().label or m.label
			end,
			description = function(): string
				if last_visible(id, value) then
					return ui.t("settings.providers.models.last_stays"):get()
				end
				local d = now:get().description
				return if type(d) == "string" then d else ""
			end,
			control = switch,
		},
	}
end

local function choose_all(id: string)
	local list = listed(id)
	if #list == 0 then
		return
	end
	local now = table.clone(hidden.hidden:peek())
	if hidden_count(id) > 0 then
		for _, m in list do
			now[m.value] = nil
		end
	else
		local keep = list[1].value
		for _, m in list do
			if m.default == true then
				keep = m.value
				break
			end
		end
		for _, m in list do
			if m.value ~= keep then
				now[m.value] = true
			end
		end
	end
	hidden.hidden:set(now)
end

local function head(id: string): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		ui.show(function(): boolean
			return #listed(id) > 8
		end, ds.SearchField {
			value = query(id),
			size = "sm",
			w_full = true,
			name = ui.t("settings.providers.models.search"),
			placeholder = ui.t("settings.providers.models.search"),
		}),
		ui.row {
			w_full = true,
			px = ds.Settings.inset(),
			items = "center",
			gap = "$space.3",
			ui.show(function(): boolean
				return hidden_count(id) > 0
			end, quiet(function(): string
				return ui.t("settings.providers.models.hidden_count", { n = hidden_count(id) }):get()
			end)),
			ui.div { grow = 1 },
			ds.Button {
				function(): string
					return ui.t(if hidden_count(id) > 0 then "settings.providers.models.show_all" else "settings.providers.models.hide_all"):get()
				end,
				tone = "secondary",
				size = "sm",
				on_click = function()
					choose_all(id)
				end,
			},
		},
	}
end

local function list_body(id: string, filtered: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		head(id),
		ui.column {
			w_full = true,
			ds.Settings.Each(filtered, function(m: any, _i: number, now: State<any>): Node
				return model_row(id, m, now)
			end, { key = by_value }),
			ui.show(function(): boolean
				return #filtered:get() == 0
			end, ui.column {
				w_full = true,
				px = ds.Settings.inset(),
				quiet(ui.t("settings.providers.models.no_match")),
			}),
		},
		ui.column {
			w_full = true,
			px = ds.Settings.inset(),
			quiet(ui.t("settings.providers.models.note")),
		},
	}
end

local function empty(): Node
	return ui.column {
		w_full = true,
		px = ds.Settings.inset(),
		quiet(ui.t("settings.providers.models.empty")),
	}
end

function M.view(id: string): Node
	local filtered = ui.computed(function(): { any }
		local q = string.lower(query(id):get())
		local out = {}
		for _, m in listed(id) do
			if q == "" or matches(m, q) then
				table.insert(out, m)
			end
		end
		return out
	end)
	local function kind(): string
		if (store.catalog:get() :: any).state ~= "ready" then
			return "loading"
		end
		return if #listed(id) == 0 then "empty" else "list"
	end
	local function body(k: string): Node
		if k == "loading" then
			return ds.ProviderCard.Loading()
		elseif k == "empty" then
			return empty()
		end
		return list_body(id, filtered)
	end
	return ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end

return M
