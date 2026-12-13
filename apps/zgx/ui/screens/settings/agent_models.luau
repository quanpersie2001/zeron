-- Settings → Providers → an agent's Models tab: which of its models the pickers offer on the shown device, which one new chats start on, custom models and their order

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local store = require("@app/screens/chat/store")
local hidden = require("@account/hidden_models")
local sessions = require("@account/sessions")
local toast = require("@ds/toast")

local M = {}

type Context = {
	shown_device: () -> string?,
	device_name: () -> string,
	engine_params: (params: { [string]: any }) -> { [string]: any },
}

local active: { [string]: number } = {}
local prefs_active: { [string]: number } = {}
local requests = 0

local function query(id: string): State<string>
	return ui.state(`settings_agent_models_query_{id}`, "")
end

local function own(id: string): State<any>
	return ui.state(`settings_agent_models_catalog_{id}`, { state = "idle", device = "", models = {} } :: any)
end

local function prefs(id: string): State<any>
	return ui.state(`settings_agent_models_prefs_{id}`, { state = "idle", device = "" } :: any)
end

local function custom_text(id: string): State<string>
	return ui.state(`settings_agent_models_custom_{id}`, "")
end

local function custom_error(id: string): State<string>
	return ui.state(`settings_agent_models_custom_error_{id}`, "")
end

local function refreshing(id: string): State<boolean>
	return ui.state(`settings_agent_models_refreshing_{id}`, false)
end

local function failure_word(err: any): string
	if type(err) == "table" and type(err.message) == "string" then
		return err.message
	end
	return if type(err) == "string" then err else ""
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

local function model_id(value: string): string
	return string.match(value, "^[^/]+/(.+)$") or value
end

local function view_of(id: string, c: Context): any?
	local now = prefs(id):get()
	if now.device ~= device_id(c.shown_device()) then
		return nil
	end
	return now.view
end

local function has(list: any, item: string): boolean
	return type(list) == "table" and table.find(list, item) ~= nil
end

local function custom_ids(view: any?): { [string]: string | boolean }
	local out: { [string]: string | boolean } = {}
	for _, m in if view then view.custom or {} else {} do
		if type(m) == "table" and type(m.id) == "string" then
			out[m.id] = if type(m.label) == "string" and m.label ~= "" then m.label else true
		end
	end
	return out
end

local function listed(id: string, catalog: any, view: any?): { any }
	local out = {}
	local seen: { [string]: boolean } = {}
	local custom = custom_ids(view)
	for _, m in (catalog:get() :: any).models or {} do
		if type(m) == "table" and m.harness == id then
			local row = m
			local mid = model_id(m.value)
			if custom[mid] and not m.custom then
				row = table.clone(m)
				row.custom = true
			end
			seen[mid] = true
			table.insert(out, row)
		end
	end
	for _, m in if view then view.custom or {} else {} do
		if type(m) == "table" and type(m.id) == "string" and not seen[m.id] then
			local label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id
			table.insert(out, { value = `{id}/{m.id}`, label = label, harness = id, custom = true })
		end
	end
	local order = if view and type(view.order) == "table" then view.order else {}
	if #order == 0 then
		return out
	end
	local rank: { [string]: number } = {}
	for i, mid in order do
		rank[mid] = i
	end
	local index: { [any]: number } = {}
	for i, m in out do
		index[m] = i
	end
	table.sort(out, function(a: any, b: any): boolean
		local ra, rb = rank[model_id(a.value)] or math.huge, rank[model_id(b.value)] or math.huge
		if ra ~= rb then
			return ra < rb
		end
		return index[a] < index[b]
	end)
	return out
end

local function is_hidden(m: any, view: any?): boolean
	return view ~= nil and m.custom ~= true and has(view.hidden, model_id(m.value))
end

local function is_default(m: any, view: any?): boolean
	return view ~= nil and view.default == model_id(m.value)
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

local function load_prefs(id: string, c: Context, device: string, moved: number)
	requests += 1
	local mine = requests
	prefs_active[id] = mine
	local into = prefs(id)
	local before = into:peek()
	into:set({ state = "loading", device = device, moved = moved, view = if before.device == device then before.view else nil })
	host.call("settings.engine", { method = "GetAgentModels", params = c.engine_params({ harness = id }) }):after(function(v: any)
		if prefs_active[id] ~= mine then
			return
		end
		prefs_active[id] = nil
		if device_id(c.shown_device()) ~= device then
			return
		end
		if type(v) == "table" then
			into:set({ state = "ready", device = device, moved = moved, view = v })
		else
			into:set({ state = "failed", device = device, moved = moved })
		end
	end, function(err: any)
		if prefs_active[id] ~= mine then
			return
		end
		prefs_active[id] = nil
		if device_id(c.shown_device()) ~= device then
			return
		end
		into:set({ state = if failure_word(err) == "outdated" then "outdated" else "failed", device = device, moved = moved })
	end)
end

local function error_text(code: string?): string
	local known = {
		empty = true,
		too_long = true,
		control = true,
		dash = true,
		spaces = true,
		duplicate = true,
		too_many = true,
		listed = true,
		newer_file = true,
	}
	if code and known[code] then
		return ui.t(`settings.providers.models.errors.{code}`):get()
	end
	return ui.t("settings.providers.models.errors.couldnt_save"):get()
end

local function first_code(v: any): string?
	for _, e in if type(v) == "table" and type(v.errors) == "table" then v.errors else {} do
		if type(e) == "table" and type(e.code) == "string" then
			return e.code
		end
	end
	return nil
end

local function save(id: string, c: Context, patch: { [string]: any }, done: ((code: string?) -> ())?)
	local device = device_id(c.shown_device())
	local into = prefs(id)
	local function settle(code: string)
		into:set(table.clone(into:peek()))
		if done then
			done(code)
		else
			toast.show { title = error_text(code), tone = "danger" }
		end
	end
	host.call("settings.engine", { method = "SetAgentModels", params = c.engine_params({ harness = id, patch = patch }) }):after(function(v: any)
		if device_id(c.shown_device()) ~= device then
			return
		end
		if type(v) == "table" and v.ok == true and type(v.view) == "table" then
			into:set({ state = "ready", device = device, moved = into:peek().moved, view = v.view })
			if done then
				done(nil)
			end
		else
			settle(first_code(v) or "couldnt_save")
		end
	end, function(err: any)
		if device_id(c.shown_device()) ~= device then
			return
		end
		if failure_word(err) == "outdated" then
			into:set({ state = "outdated", device = device, moved = into:peek().moved })
			return
		end
		settle("couldnt_save")
	end)
end

local function load(id: string, c: Context, device: string, force: boolean?)
	requests += 1
	local mine = requests
	active[id] = mine
	local into = own(id)
	local before = into:peek()
	local kept = if before.device == device then before.models else {}
	into:set({ state = "loading", device = device, models = kept })
	local params: { [string]: any } = { harness = id }
	if force then
		params.force = true
		refreshing(id):set(true)
	end
	host.call("settings.engine", { method = "ListModels", params = c.engine_params(params) }):after(function(v: any)
		if force then
			refreshing(id):set(false)
		end
		local current = active[id] == mine
		if current then
			active[id] = nil
		end
		if not current or device_id(c.shown_device()) ~= device then
			return
		end
		into:set({ state = "ready", device = device, models = model_rows(id, v) })
	end, function()
		if force then
			refreshing(id):set(false)
		end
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

local function last_visible(m: any, view: any?, counts: any): boolean
	return not is_hidden(m, view) and counts:get().visible == 1
end

local function locked(m: any, view: any?, counts: any): boolean
	return last_visible(m, view, counts) or is_default(m, view)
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

local function editable(id: string, c: Context): boolean
	return view_of(id, c) ~= nil
end

local function move(id: string, c: Context, rows: any, value: string, by: number)
	local view = view_of(id, c)
	if not view then
		return
	end
	local ids: { string } = {}
	local at = nil
	for i, m in rows:peek() do
		table.insert(ids, model_id(m.value))
		if m.value == value then
			at = i
		end
	end
	local to = if at then at + by else nil
	if not at or not to or to < 1 or to > #ids then
		return
	end
	ids[at], ids[to] = ids[to], ids[at]
	save(id, c, { order = ids })
end

local function model_row(id: string, c: Context, rows: any, m: any, now: State<any>, counts: any): Node
	local value = m.value
	local function view(): any?
		return view_of(id, c)
	end
	local function row_locked(): boolean
		return locked(m, view(), counts)
	end
	local shown = ui.state(`settings_agent_model_shown_{value}`, not is_hidden(m, view()))
	ui.effect(function()
		shown:set(not is_hidden(m, view()))
	end)
	local switch = ds.Switch {
		value = shown,
		label = ui.t("settings.providers.models.show_in_picker", { name = m.label }),
		disabled = function(): boolean
			return not editable(id, c)
		end,
		on_change = function(on: boolean)
			if not editable(id, c) or (not on and row_locked()) then
				shown:set(not is_hidden(m, view()))
				return
			end
			local mid = model_id(value)
			save(id, c, { hidden = if on then { remove = { mid } } else { add = { mid } } })
		end,
	}
	local function step(icon: string, key: string, by: number): Node
		return ds.IconButton {
			icon = icon,
			label = ui.t(key, { name = m.label }),
			size = "sm",
			tone = "quiet",
			disabled = function(): boolean
				if not editable(id, c) or query(id):get() ~= "" then
					return true
				end
				local list = rows:get()
				local first, last = list[1], list[#list]
				return (by < 0 and first ~= nil and first.value == value) or (by > 0 and last ~= nil and last.value == value)
			end,
			on_click = function()
				move(id, c, rows, value, by)
			end,
		}
	end
	local control = ui.row {
		gap = "$space.1",
		items = "center",
		step("arrow-up", "settings.providers.models.move_up", -1),
		step("arrow-down", "settings.providers.models.move_down", 1),
		if m.custom
			then ds.IconButton {
				icon = "trash-bin-minimalistic",
				label = ui.t("settings.providers.models.remove_custom", { name = m.label }),
				size = "sm",
				tone = "quiet",
				disabled = function(): boolean
					return not editable(id, c)
				end,
				on_click = function()
					save(id, c, { custom = { remove = { model_id(value) } } })
				end,
			}
			else switch,
	}
	return ui.div {
		w_full = true,
		ds.Settings.Row {
			label = function(): string
				return now:get().label or m.label
			end,
			badge = if m.custom then ds.Badge { ui.t("settings.providers.models.custom"), size = "sm" } else nil,
			description = function(): string
				local v = view()
				if is_default(m, v) then
					return ui.t("settings.providers.models.default_stays"):get()
				end
				if last_visible(m, v, counts) and not m.custom then
					return ui.t("settings.providers.models.last_stays"):get()
				end
				local d = now:get().description
				return if type(d) == "string" then d else ""
			end,
			control = control,
		},
	}
end

local function choose_all(id: string, c: Context, rows: any)
	local view = view_of(id, c)
	local list = rows:peek()
	if #list == 0 or not view then
		return
	end
	local shown: { string } = {}
	local hide: { string } = {}
	for _, m in list do
		if is_hidden(m, view) then
			table.insert(shown, model_id(m.value))
		end
	end
	if #shown > 0 then
		save(id, c, { hidden = { remove = shown } })
		return
	end
	local keep = list[1].value
	for _, flag in { "default", "user_default" } do
		for _, m in list do
			if (flag == "user_default" and is_default(m, view)) or (flag == "default" and m.default == true) then
				keep = m.value
				break
			end
		end
	end
	for _, m in list do
		if m.value ~= keep and not m.custom then
			table.insert(hide, model_id(m.value))
		end
	end
	if #hide > 0 then
		save(id, c, { hidden = { add = hide } })
	end
end

local function default_select(id: string, c: Context, rows: any): Node
	local chosen = ui.state(`settings_agent_models_default_{id}`, "")
	ui.effect(function()
		local v = view_of(id, c)
		local want = if v and type(v.default) == "string" then v.default else ""
		if chosen:peek() ~= want then
			chosen:set(want)
		end
	end)
	return ds.Settings.Row {
		label = ui.t("settings.providers.models.default_label"),
		description = ui.t("settings.providers.models.default_description"),
		control = ds.Select {
			value = chosen,
			name = ui.t("settings.providers.models.default_label"),
			w = 200,
			disabled = function(): boolean
				return not editable(id, c)
			end,
			options = function(): { any }
				local v = view_of(id, c)
				local out: { any } = { { value = "", label = ui.t("settings.providers.models.default_agent"):get() } }
				for _, m in rows:get() do
					if not is_hidden(m, v) then
						table.insert(out, { value = model_id(m.value), label = m.label })
					end
				end
				return out
			end,
			on_change = function(v: string)
				save(id, c, { default = v })
			end,
		},
	}
end

local function add_custom(id: string, c: Context, rows: any)
	local text = string.match(custom_text(id):peek(), "^%s*(.-)%s*$") or ""
	if text == "" then
		custom_error(id):set(error_text("empty"))
		return
	end
	for _, m in rows:peek() do
		if model_id(m.value) == text then
			custom_error(id):set(error_text(if m.custom then "duplicate" else "listed"))
			return
		end
	end
	save(id, c, { custom = { put = { { id = text } } } }, function(code: string?)
		if code then
			custom_error(id):set(error_text(code))
		else
			custom_error(id):set("")
			custom_text(id):set("")
		end
	end)
end

local function custom_row(id: string, c: Context, rows: any): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.models.add_custom"),
		description = ui.t("settings.providers.models.custom_note"),
		stacked = true,
		control = ui.row {
			w_full = true,
			gap = "$space.2",
			items = "start",
			ds.TextField {
				value = custom_text(id),
				name = ui.t("settings.providers.models.custom_id"),
				placeholder = ui.t("settings.providers.models.custom_id"),
				mono = true,
				grow = 1,
				error = function(): string?
					local e = custom_error(id):get()
					return if e == "" then nil else e
				end,
				on_commit = function()
					add_custom(id, c, rows)
				end,
			},
			ds.Button {
				ui.t("settings.providers.models.add"),
				tone = "secondary",
				size = "sm",
				on_click = function()
					add_custom(id, c, rows)
				end,
			},
		},
	}
end

local function prefs_note(id: string, c: Context): Node
	return ui.show(function(): boolean
		local now = prefs(id):get()
		return now.device == device_id(c.shown_device()) and (now.state == "outdated" or now.state == "failed")
	end, function(): Node
		return ui.row {
			w_full = true,
			px = ds.Settings.inset(),
			items = "center",
			gap = "$space.3",
			quiet(function(): string
				if prefs(id):get().state == "outdated" then
					return ui.t("settings.providers.runtime.outdated", { device = c.device_name() }):get()
				end
				return ui.t("settings.providers.models.prefs_couldnt_load"):get()
			end),
			ui.div { grow = 1 },
			ui.show(function(): boolean
				return prefs(id):get().state == "failed"
			end, ds.Button {
				ui.t("common.retry"),
				tone = "secondary",
				size = "sm",
				on_click = function()
					load_prefs(id, c, device_id(c.shown_device()), hidden.moved:peek())
				end,
			}),
		}
	end)
end

local function head(id: string, c: Context, rows: any, counts: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		prefs_note(id, c),
		default_select(id, c, rows),
		ui.show(function(): boolean
			local v = view_of(id, c)
			return v ~= nil and v.customSupported == true
		end, function(): Node
			return custom_row(id, c, rows)
		end),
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
				ui.t("settings.providers.models.refresh"),
				tone = "secondary",
				size = "sm",
				disabled = function(): boolean
					return refreshing(id):get()
				end,
				on_click = function()
					load(id, c, device_id(c.shown_device()), true)
				end,
			},
			ds.Button {
				function(): string
					return ui.t(if counts:get().hidden > 0 then "settings.providers.models.show_all" else "settings.providers.models.hide_all"):get()
				end,
				tone = "secondary",
				size = "sm",
				disabled = function(): boolean
					return not editable(id, c)
				end,
				on_click = function()
					choose_all(id, c, rows)
				end,
			},
		},
	}
end

local function list_body(id: string, c: Context, rows: any, counts: any, filtered: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		head(id, c, rows, counts),
		ui.column {
			w_full = true,
			ds.Settings.Each(filtered, function(m: any, _i: number, now: State<any>): Node
				return model_row(id, c, rows, m, now, counts)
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
	local last_prefs = prefs(id):peek()
	if prefs_active[id] == nil and last_prefs.state ~= "idle" then
		prefs(id):set({ state = "idle", device = last_prefs.device, moved = last_prefs.moved, view = last_prefs.view })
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
	ui.effect(function()
		local moved = hidden.moved:get()
		local device = device_id(c.shown_device())
		local now = prefs(id):peek()
		if now.device == device and now.moved == moved and now.state ~= "idle" and not (now.state == "loading" and prefs_active[id] == nil) then
			return
		end
		load_prefs(id, c, device, moved)
	end)
	local rows = ui.computed(function(): { any }
		return listed(id, catalog, view_of(id, c))
	end)
	local counts = ui.computed(function(): any
		local view = view_of(id, c)
		local total, visible = 0, 0
		for _, m in rows:get() do
			total += 1
			if not is_hidden(m, view) then
				visible += 1
			end
		end
		return { total = total, visible = visible, hidden = total - visible }
	end)
	local filtered = ui.computed(function(): { any }
		local q = if counts:get().total > 8 then fold(query(id):get()) else ""
		local out = {}
		for _, m in rows:get() do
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
		if #rows:get() > 0 then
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
		return list_body(id, c, rows, counts, filtered)
	end
	return ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end

return M
