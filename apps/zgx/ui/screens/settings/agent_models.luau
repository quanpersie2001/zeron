-- Settings → Providers → an agent's Models tab: which of its models the pickers offer on this computer

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local store = require("@app/screens/chat/store")
local hidden = require("@account/hidden_models")
local sessions = require("@account/sessions")

local M = {}

type Context = {
	shown_device: () -> string?,
	engine_params: (params: { [string]: any }) -> { [string]: any },
}

local active: { [string]: number } = {}
local requests = 0

local function query(id: string): State<string>
	return ui.state(`settings_agent_models_query_{id}`, "")
end

local function own(id: string): State<any>
	return ui.state(`settings_agent_models_catalog_{id}`, { state = "idle", device = "", models = {} } :: any)
end

local function device_id(device: string?): string
	if device ~= nil and device ~= "" then
		return device
	end
	for _, d in sessions.now:get().devices or {} do
		if d.here then
			return d.id
		end
	end
	return ""
end

local function same_device(a: string?, b: string?): boolean
	return device_id(a) == device_id(b)
end

local function shared_catalog(id: string, picked: string?, shared: any): any?
	if not same_device(picked, shared.device) then
		return nil
	end
	for _, m in shared.models or {} do
		if type(m) == "table" and m.harness == id then
			return shared
		end
	end
	return nil
end

local function listed(id: string, catalog: any): { any }
	local out = {}
	for _, m in (catalog:get() :: any).models or {} do
		if type(m) == "table" and m.harness == id then
			table.insert(out, m)
		end
	end
	return out
end

local function model_rows(id: string, answer: any): { any }
	local out = {}
	if type(answer) ~= "table" then
		return out
	end
	for _, m in answer do
		if type(m) == "table" and type(m.id) == "string" and m.id ~= "" then
			local row = table.clone(m)
			row.value = `{id}/{m.id}`
			row.label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id
			row.harness = id
			table.insert(out, row)
		end
	end
	return out
end

local function load(id: string, c: Context, device: string)
	requests += 1
	local mine = requests
	active[id] = mine
	local into = own(id)
	local before = into:peek()
	local kept = if before.device == device then before.models else {}
	into:set({ state = "loading", device = device, models = kept })
	host.call("settings.engine", { method = "ListModels", params = c.engine_params({ harness = id }) }):after(function(v: any)
		local current = active[id] == mine
		if current then
			active[id] = nil
		end
		if not current or device_id(c.shown_device()) ~= device then
			return
		end
		into:set({ state = "ready", device = device, models = model_rows(id, v) })
	end, function()
		local current = active[id] == mine
		if current then
			active[id] = nil
		end
		if not current or device_id(c.shown_device()) ~= device then
			return
		end
		into:set({ state = "failed", device = device, models = kept })
	end)
end

local function last_visible(value: string, counts: any): boolean
	return not hidden.is(value) and counts:get().visible == 1
end

local function model_id(value: string): string
	return string.match(value, "^[^/]+/(.+)$") or value
end

local ACCENTS: { [string]: string } = {
	a = "àáâãäåāăąǎÀÁÂÃÄÅĀĂĄǍ",
	c = "çćĉċčÇĆĈĊČ",
	d = "ďđðĎĐÐ",
	e = "èéêëēĕėęěÈÉÊËĒĔĖĘĚ",
	g = "ĝğġģĜĞĠĢ",
	h = "ĥħĤĦ",
	i = "ìíîïĩīĭįıÌÍÎÏĨĪĬĮİ",
	j = "ĵĴ",
	k = "ķĶ",
	l = "ĺļľŀłĹĻĽĿŁ",
	n = "ñńņňŉÑŃŅŇ",
	o = "òóôõöøōŏőÒÓÔÕÖØŌŎŐ",
	r = "ŕŗřŔŖŘ",
	s = "śŝşšŚŜŞŠ",
	t = "ţťŧŢŤŦ",
	u = "ùúûüũūŭůűųÙÚÛÜŨŪŬŮŰŲ",
	w = "ŵŴ",
	y = "ýÿŷÝŶ",
	z = "źżžŹŻŽ",
}
local FOLD: { [string]: string } = {}
for ascii, chars in ACCENTS do
	for ch in string.gmatch(chars, utf8.charpattern) do
		FOLD[ch] = ascii
	end
end
FOLD["æ"] = "ae"
FOLD["Æ"] = "ae"
FOLD["œ"] = "oe"
FOLD["Œ"] = "oe"
FOLD["ß"] = "ss"
FOLD["ẞ"] = "ss"
FOLD["þ"] = "th"
FOLD["Þ"] = "th"

local function fold(text: string): string
	return string.lower((string.gsub(text, utf8.charpattern, function(ch: string): string
		return FOLD[ch] or ch
	end)))
end

local function matches(m: any, q: string): boolean
	local label = fold(if type(m.label) == "string" then m.label else "")
	if string.find(label, q, 1, true) then
		return true
	end
	return string.find(fold(model_id(if type(m.value) == "string" then m.value else "")), q, 1, true) ~= nil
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

local function model_row(m: any, now: State<any>, counts: any): Node
	local value = m.value
	local shown = ui.state(`settings_agent_model_shown_{value}`, not hidden.is(value))
	ui.effect(function()
		shown:set(not hidden.is(value))
	end)
	local switch = ds.Switch {
		value = shown,
		label = ui.t("settings.providers.models.show_in_picker", { name = m.label }),
		on_change = function(on: boolean)
			if not on and last_visible(value, counts) then
				shown:set(true)
				return
			end
			hidden.set(value, not on)
		end,
	}
	return ui.div {
		w_full = true,
		opacity = function()
			return if last_visible(value, counts) then "$zeron.disabled" else 1
		end,
		disabled = function()
			return last_visible(value, counts)
		end,
		ds.Settings.Row {
			label = function(): string
				return now:get().label or m.label
			end,
			description = function(): string
				if last_visible(value, counts) then
					return ui.t("settings.providers.models.last_stays"):get()
				end
				local d = now:get().description
				return if type(d) == "string" then d else ""
			end,
			control = switch,
		},
	}
end

local function choose_all(id: string, catalog: any)
	local list = listed(id, catalog)
	if #list == 0 then
		return
	end
	local now = table.clone(hidden.hidden:peek())
	local hidden_now = 0
	for _, m in list do
		if hidden.is(m.value) then
			hidden_now += 1
		end
	end
	if hidden_now > 0 then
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

local function head(id: string, catalog: any, counts: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		ui.show(function(): boolean
			return counts:get().total > 8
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
				return counts:get().hidden > 0
			end, quiet(function(): string
				return ui.t("settings.providers.models.hidden_count", { n = counts:get().hidden }):get()
			end)),
			ui.div { grow = 1 },
			ds.Button {
				function(): string
					return ui.t(if counts:get().hidden > 0 then "settings.providers.models.show_all" else "settings.providers.models.hide_all"):get()
				end,
				tone = "secondary",
				size = "sm",
				on_click = function()
					choose_all(id, catalog)
				end,
			},
		},
	}
end

local function list_body(id: string, catalog: any, counts: any, filtered: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		head(id, catalog, counts),
		ui.column {
			w_full = true,
			ds.Settings.Each(filtered, function(m: any, _i: number, now: State<any>): Node
				return model_row(m, now, counts)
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

local function failed(retry: () -> ()): Node
	return ui.column {
		w_full = true,
		px = ds.Settings.inset(),
		gap = "$space.3",
		quiet(ui.t("settings.providers.models.couldnt_load")),
		ui.row {
			ds.Button {
				ui.t("common.retry"),
				tone = "secondary",
				size = "sm",
				on_click = retry,
			},
		},
	}
end

function M.view(id: string, c: Context): Node
	local last = own(id):peek()
	if active[id] == nil and last.state ~= "idle" then
		own(id):set({ state = "idle", device = last.device, models = last.models })
	end
	local catalog = ui.computed(function(): any
		local shared = store.catalog:get() :: any
		local picked = c.shown_device()
		if shared_catalog(id, picked, shared) then
			return shared
		end
		local device = device_id(picked)
		local mine = own(id):get()
		if mine.device == device then
			return mine
		end
		return { state = "loading", device = device, models = {} }
	end)
	ui.effect(function()
		local picked = c.shown_device()
		local shared = store.catalog:get() :: any
		if shared_catalog(id, picked, shared) then
			return
		end
		local device = device_id(picked)
		local mine = own(id):get()
		if mine.device == device then
			if mine.state == "ready" or mine.state == "failed" then
				return
			end
			if mine.state == "loading" and active[id] ~= nil then
				return
			end
		end
		load(id, c, device)
	end)
	local counts = ui.computed(function(): any
		local total, visible = 0, 0
		for _, m in listed(id, catalog) do
			total += 1
			if not hidden.is(m.value) then
				visible += 1
			end
		end
		return { total = total, visible = visible, hidden = total - visible }
	end)
	local filtered = ui.computed(function(): { any }
		local q = if counts:get().total > 8 then fold(query(id):get()) else ""
		local out = {}
		for _, m in listed(id, catalog) do
			if q == "" or matches(m, q) then
				table.insert(out, m)
			end
		end
		return out
	end)
	local function kind(): string
		local now = catalog:get()
		if now.state == "failed" then
			return "failed"
		end
		if #listed(id, catalog) > 0 then
			return "list"
		end
		return if now.state == "ready" then "empty" else "loading"
	end
	local function body(k: string): Node
		if k == "loading" then
			return ds.ProviderCard.Loading()
		elseif k == "failed" then
			return failed(function()
				load(id, c, device_id(c.shown_device()))
			end)
		elseif k == "empty" then
			return empty()
		end
		return list_body(id, catalog, counts, filtered)
	end
	return ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end

return M
