-- Settings → Providers → an agent's Models tab: which of its models the pickers offer on the shown device, which one new chats start on, custom models and their order

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local Icon = require("@ds/icon")
local store = require("@app/screens/chat/store")
local hidden = require("@account/hidden_models")
local favorite_migration = require("@account/model_favorites")
local writes = require("@account/agent_model_writes")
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
local applied: { [string]: number } = {}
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
	for _, m in shared.update_required or {} do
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

local function copy_strings(list: any): { string }
	local out: { string } = {}
	for _, value in if type(list) == "table" then list else {} do
		if type(value) == "string" then
			table.insert(out, value)
		end
	end
	return out
end

local function custom_entry(view: any?, mid: string): any?
	for _, m in if view then view.custom or {} else {} do
		if type(m) == "table" and m.id == mid then
			return m
		end
	end
	return nil
end

local function same_strings(a: any, b: any): boolean
	local left, right = copy_strings(a), copy_strings(b)
	if #left ~= #right then
		return false
	end
	for i, value in left do
		if right[i] ~= value then
			return false
		end
	end
	return true
end

local function listed(id: string, catalog: any, view: any?): { any }
	local out = {}
	local seen: { [string]: boolean } = {}
	local custom = custom_ids(view)
	for _, m in (catalog:get() :: any).models or {} do
		if type(m) == "table" and m.harness == id then
			local row = m
			local mid = model_id(m.value)
			if custom[mid] then
				row = table.clone(m)
				row.custom = true
				row.label = if type(custom[mid]) == "string" then custom[mid] else mid
			end
			seen[mid] = true
			table.insert(out, row)
		end
	end
	for _, m in if view then view.custom or {} else {} do
		if type(m) == "table" and type(m.id) == "string" and not seen[m.id] then
			seen[m.id] = true
			local label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id
			table.insert(out, { value = `{id}/{m.id}`, label = label, harness = id, custom = true })
		end
	end
	for _, mid in if view and type(view.favorites) == "table" then view.favorites else {} do
		if type(mid) == "string" and mid ~= "" and not seen[mid] then
			seen[mid] = true
			table.insert(out, { value = `{id}/{mid}`, label = mid, harness = id, missing = true })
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
	return view ~= nil and m.custom ~= true and m.missing ~= true and has(view.hidden, model_id(m.value))
end

local function favorites_supported(view: any?): boolean
	return view ~= nil and type(view.favorites) == "table"
end

local function is_favorite(m: any, view: any?): boolean
	return favorites_supported(view) and has(view.favorites, model_id(m.value))
end

local function actual_group(m: any, view: any?): string
	if is_favorite(m, view) then
		return "favorites"
	end
	return if is_hidden(m, view) then "hidden" else "all"
end

local function display_group(m: any, view: any?, held: any): string
	return held:get()[m.value] or actual_group(m, view)
end

local function hold_row(held: any, m: any, view: any?)
	if held:peek()[m.value] ~= nil then
		return
	end
	held:set_key({ m.value }, actual_group(m, view))
end

local function has_fast(m: any): boolean
	if m.fast == true then
		return true
	end
	for _, option in m.options or {} do
		if type(option) == "table" then
			if option.id == "fastMode" or option.id == "fast_mode" then
				return true
			end
			if option.id == "serviceTier" then
				for _, choice in option.choices or {} do
					if type(choice) == "table" and choice.id == "fast" then
						return true
					end
				end
			end
		end
	end
	return false
end

local function has_reasoning(m: any): boolean
	for _, key in { "reasoningLevels", "reasoning_levels", "efforts" } do
		if type(m[key]) == "table" and #m[key] > 0 then
			return true
		end
	end
	return false
end

local function is_default(m: any, view: any?): boolean
	return view ~= nil and view.default == model_id(m.value)
end

local function model_rows(id: string, answer: any): { any }
	local out = {}
	if type(answer) ~= "table" then
		return out
	end
	local listed = if type(answer.models) == "table" then answer.models else answer
	local lifecycle = if type(answer.lifecycle) == "table" then answer.lifecycle else {}
	for _, m in listed do
		if type(m) == "table" and type(m.id) == "string" and m.id ~= "" then
			local row = table.clone(m)
			row.value = `{id}/{m.id}`
			row.label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id
			row.harness = id
			local meta = lifecycle[m.id]
			if type(meta) == "table" then
				row.legacy = meta.legacy == true
				row.badge = if type(meta.badge) == "string" then meta.badge else nil
			end
			table.insert(out, row)
		end
	end
	return out
end

local function update_rows(id: string, answer: any): { any }
	local out = {}
	if type(answer) ~= "table" or type(answer.updateRequired) ~= "table" then
		return out
	end
	for _, m in answer.updateRequired do
		if type(m) == "table" and type(m.id) == "string" and m.id ~= "" then
			table.insert(out, {
				value = `{id}/{m.id}`,
				label = if type(m.label) == "string" and m.label ~= "" then m.label else m.id,
				harness = id,
				min_cli = if type(m.minCli) == "string" then m.minCli else nil,
			})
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
	local written = writes.epoch(id, device)
	if writes.running(id, device) then
		writes.after_empty(id, device, function()
			if prefs_active[id] == mine then
				prefs_active[id] = nil
				if device_id(c.shown_device()) == device then
					load_prefs(id, c, device, moved)
				end
			end
		end)
		return
	end
	host.call("settings.engine", { method = "GetAgentModels", params = c.engine_params({ harness = id }) }):after(function(v: any)
		if prefs_active[id] ~= mine then
			return
		end
		prefs_active[id] = nil
		if device_id(c.shown_device()) ~= device then
			return
		end
		if type(v) == "table" and ((applied[id] or 0) > mine or writes.epoch(id, device) > written) then
			into:set({ state = "ready", device = device, moved = moved, view = into:peek().view })
		elseif type(v) == "table" then
			applied[id] = mine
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

local function error_text(code: string?, field: string?): string
	if code == "too_many" and (field == "order" or field == "hidden" or field == "favorite") then
		return ui.t(`settings.providers.models.errors.{field}_too_many`):get()
	end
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
		label_control = true,
		label_too_long = true,
		unknown_effort = true,
		duplicate_effort = true,
		too_many_efforts = true,
		unknown_option = true,
		unsupported_option = true,
		duplicate_option = true,
		too_many_options = true,
	}
	if code and known[code] then
		return ui.t(`settings.providers.models.errors.{code}`):get()
	end
	return ui.t("settings.providers.models.errors.couldnt_save"):get()
end

local function first_error(v: any): (string?, string?)
	for _, e in if type(v) == "table" and type(v.errors) == "table" then v.errors else {} do
		if type(e) == "table" and type(e.code) == "string" then
			return e.code, if type(e.field) == "string" then e.field else nil
		end
	end
	return nil, nil
end

local function save(id: string, c: Context, build: () -> { [string]: any }?, done: ((code: string?, field: string?) -> ())?)
	local device = device_id(c.shown_device())
	local mine = 0
	local into = prefs(id)
	local function settle(code: string, field: string?)
		into:set(table.clone(into:peek()))
		if done then
			done(code, field)
		else
			toast.show { title = error_text(code, field), tone = "danger" }
		end
	end
	writes.save(id, device, {
		current = function(): boolean
			return device_id(c.shown_device()) == device
		end,
		build = build,
		run = function(patch: { [string]: any }): any
			requests += 1
			mine = requests
			return host.call("settings.engine", { method = "SetAgentModels", params = c.engine_params({ harness = id, patch = patch }) })
		end,
		success = function(v: any)
			if type(v) == "table" and v.ok == true and type(v.view) == "table" then
				if (applied[id] or 0) < mine then
					applied[id] = mine
					into:set({ state = "ready", device = device, moved = into:peek().moved, view = v.view })
				end
				if done then
					done(nil, nil)
				end
				if writes.canonical_device(device) == "" then
					hidden.move(store.catalog:peek())
				end
			else
				local code, field = first_error(v)
				settle(code or "couldnt_save", field)
			end
		end,
		failure = function(err: any): string?
			if failure_word(err) == "outdated" then
				into:set({ state = "outdated", device = device, moved = into:peek().moved })
				return "stop"
			end
			settle("couldnt_save")
			return nil
		end,
	})
end

local function load(id: string, c: Context, device: string, force: boolean?)
	requests += 1
	local mine = requests
	active[id] = mine
	local into = own(id)
	local before = into:peek()
	local kept = if before.device == device then before.models else {}
	local kept_updates = if before.device == device then before.update_required or {} else {}
	into:set({ state = "loading", device = device, models = kept, update_required = kept_updates })
	local params: { [string]: any } = { harness = id, withPrefs = true }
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
		into:set({ state = "ready", device = device, models = model_rows(id, v), update_required = update_rows(id, v) })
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
		into:set({ state = "failed", device = device, models = kept, update_required = kept_updates })
	end)
end

local function visible_count(rows: any, view: any?): number
	local n = 0
	for _, m in rows:peek() do
		if m.missing ~= true and not is_hidden(m, view) then
			n += 1
		end
	end
	return n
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
	local v = view_of(id, c)
	return v ~= nil and v.file ~= "newer" and v.file ~= "unreadable"
end

local function custom_changed(id: string, c: Context)
	if not shared_catalog(id, c.shown_device(), store.catalog:peek()) then
		load(id, c, device_id(c.shown_device()))
	end
end

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

local function custom_put(entry: any): { [string]: any }
	return {
		id = entry.id,
		label = entry.label,
	}
end

local function same_custom(entry: any, put: { [string]: any }): boolean
	local same_label = (if type(entry.label) == "string" then entry.label else "")
		== (if type(put.label) == "string" then put.label else "")
	local same_efforts = put.efforts == nil or same_strings(entry.efforts, put.efforts)
	local same_options = put.options == nil or same_strings(entry.options, put.options)
	return same_label and same_efforts and same_options
end

local function save_custom(
	id: string,
	c: Context,
	mid: string,
	mutate: (put: { [string]: any }, entry: any) -> (),
	done: ((code: string?, field: string?) -> ())?
)
	save(id, c, function(): { [string]: any }?
		if not editable(id, c) then
			return nil
		end
		local entry = custom_entry(view_of(id, c), mid)
		if not entry then
			return nil
		end
		local put = custom_put(entry)
		mutate(put, entry)
		if same_custom(entry, put) then
			return nil
		end
		return { custom = { put = { put } } }
	end, function(code: string?, field: string?)
		if not code then
			custom_changed(id, c)
		end
		if done then
			done(code, field)
		elseif code then
			toast.show { title = error_text(code, field), tone = "danger" }
		end
	end)
end

local function option_group(view: any?, preset: string): string
	for _, row in if view and type(view.customOptions) == "table" then view.customOptions else {} do
		if type(row) == "table" and row.id == preset then
			return if type(row.optionId) == "string" then row.optionId else preset
		end
	end
	return preset
end

local function toggle_preset(view: any?, entry: any, put: { [string]: any }, kind: string, preset: string, on: boolean)
	local out: { string } = {}
	local group = if kind == "options" then option_group(view, preset) else nil
	for _, name in copy_strings(entry[kind]) do
		local keep = name ~= preset
		if keep and on and group ~= nil then
			keep = option_group(view, name) ~= group
		end
		if keep then
			table.insert(out, name)
		end
	end
	if on then
		table.insert(out, preset)
	end
	put[kind] = out
end

local function custom_editor(id: string, c: Context, mid: string, editing: State<boolean>): Node
	local device = device_id(c.shown_device())
	local first = custom_entry(view_of(id, c), mid)
	local first_label = if first and type(first.label) == "string" then first.label else ""
	local label_text = ui.state(`settings_agent_model_label_{id}_{device}_{mid}`, first_label)
	local label_error = ui.state(`settings_agent_model_label_error_{id}_{device}_{mid}`, "")
	local label_focused = ui.state(`settings_agent_model_label_focused_{id}_{device}_{mid}`, false)
	local label_dirty = ui.state(`settings_agent_model_label_dirty_{id}_{device}_{mid}`, false)
	ui.effect(function()
		local entry = custom_entry(view_of(id, c), mid)
		local saved = if entry and type(entry.label) == "string" then entry.label else ""
		if label_text:get() == saved then
			label_dirty:set(false)
		end
		if not label_focused:get() and not label_dirty:get() and label_text:peek() ~= saved then
			label_text:set(saved)
		end
	end)
	local function commit_label(text: string)
		local want = trimmed(text)
		label_text:set(want)
		local entry = custom_entry(view_of(id, c), mid)
		local saved = if entry and type(entry.label) == "string" then entry.label else ""
		if want == saved then
			label_dirty:set(false)
			label_error:set("")
			return
		end
		label_dirty:set(true)
		save_custom(id, c, mid, function(put: { [string]: any }, _entry: any)
			put.label = if want == "" then nil else want
		end, function(code: string?, field: string?)
			if code then
				label_error:set(error_text(code, field))
			else
				label_error:set("")
				label_dirty:set(false)
			end
		end)
	end
	local function preset_checkbox(kind: string, preset: any): Node
		local name = if type(preset.label) == "string" then preset.label else preset.id
		return ds.Checkbox {
			value = function(): boolean
				local entry = custom_entry(view_of(id, c), mid)
				return entry ~= nil and has(entry[kind], preset.id)
			end,
			label = name,
			name = name,
			disabled = function(): boolean
				return not editable(id, c)
			end,
			on_change = function(on: boolean)
				save_custom(id, c, mid, function(put: { [string]: any }, entry: any)
					toggle_preset(view_of(id, c), entry, put, kind, preset.id, on)
				end)
			end,
		}
	end
	local function preset_list(key: string): any
		return ui.computed(function(): { any }
			local v = view_of(id, c)
			local rows: { any } = {}
			for _, preset in if v and type(v[key]) == "table" then v[key] else {} do
				if type(preset) == "table" and type(preset.id) == "string" then
					table.insert(rows, preset)
				end
			end
			return rows
		end)
	end
	local effort_presets = preset_list("customEfforts")
	local option_presets = preset_list("customOptions")
	local function any_presets(): boolean
		return #effort_presets:get() > 0 or #option_presets:get() > 0
	end
	local function preset_section(kind: string, presets: any, title: string): Node
		return ui.show(function(): boolean
			return #presets:get() > 0
		end, ui.column {
			w_full = true,
			gap = "$zeron.space.tight",
			quiet(ui.t(title)),
			ui.column {
				w_full = true,
				gap = "$space.2",
				ui.each(presets, function(preset: any): Node
					return preset_checkbox(kind, preset)
				end, {
					key = function(preset: any): string
						return preset.id
					end,
					w_full = true,
				}),
			},
		})
	end
	local efforts = preset_section("efforts", effort_presets, "settings.providers.models.custom_efforts")
	local options = preset_section("options", option_presets, "settings.providers.models.custom_options")
	return ui.show(function(): boolean
		return editing:get() and custom_entry(view_of(id, c), mid) ~= nil
	end, ui.column {
		w_full = true,
		ds.Settings.Rule(),
		ui.column {
			w_full = true,
			px = "$space.4",
			py = "$space.3",
			gap = "$space.3",
			ui.column {
				w_full = true,
				gap = "$zeron.space.tight",
				quiet(ui.t("settings.providers.models.custom_display_name")),
				ds.TextField {
					value = label_text,
					name = ui.t("settings.providers.models.custom_display_name"),
					placeholder = mid,
					w_full = true,
					disabled = function(): boolean
						return not editable(id, c)
					end,
					error = function(): string?
						local e = label_error:get()
						return if e == "" then nil else e
					end,
					on_focus_change = function(on: boolean)
						label_focused:set(on)
					end,
					on_commit = commit_label,
				},
				ui.row {
					w_full = true,
					justify = "end",
					ds.Button {
						ui.t("settings.providers.models.save_display_name"),
						tone = "secondary",
						size = "sm",
						disabled = function(): boolean
							local entry = custom_entry(view_of(id, c), mid)
							local saved = if entry and type(entry.label) == "string" then entry.label else ""
							return not editable(id, c) or trimmed(label_text:get()) == saved
						end,
						on_click = function()
							commit_label(label_text:peek())
						end,
					},
				},
			},
			ui.show(any_presets, quiet(ui.t("settings.providers.models.custom_presets_note"))),
			efforts,
			options,
		},
	})
end

local function move(id: string, c: Context, rows: any, value: string, by: number)
	save(id, c, function(): { [string]: any }?
		local view = view_of(id, c)
		if not view or not editable(id, c) then
			return nil
		end
		local placed: { [string]: boolean } = {}
		for _, mid in if type(view.order) == "table" then view.order else {} do
			placed[mid] = true
		end
		local ids: { string } = {}
		local at, last_placed = nil, 0
		for _, m in rows:peek() do
			if m.missing ~= true then
				local mid = model_id(m.value)
				table.insert(ids, mid)
				if m.value == value then
					at = #ids
				end
				if placed[mid] then
					last_placed = #ids
				end
			end
		end
		local to = if at then at + by else nil
		if not at or not to or to < 1 or to > #ids then
			return nil
		end
		ids[at], ids[to] = ids[to], ids[at]
		return { order = table.move(ids, 1, math.max(at, to, last_placed), 1, {}) }
	end)
end

local function model_row(id: string, c: Context, rows: any, m: any, now: State<any>, counts: any, held: any): Node
	local value = m.value
	local function view(): any?
		return view_of(id, c)
	end
	local function row_locked(): boolean
		return locked(m, view(), counts)
	end
	local function favorite_on(): boolean
		return is_favorite(m, view())
	end
	local shown = ui.state(`settings_agent_model_shown_{value}`, not is_hidden(m, view()))
	ui.effect(function()
		shown:set(not is_hidden(m, view()))
	end)
	local switch = ds.Switch {
		value = shown,
		label = ui.t("settings.providers.models.show_in_picker", { name = m.label }),
		disabled = function(): boolean
			return m.missing == true or not editable(id, c)
		end,
		on_change = function(on: boolean)
			if not editable(id, c) or (not on and row_locked()) then
				shown:set(not is_hidden(m, view()))
				return
			end
			hold_row(held, m, view())
			local mid = model_id(value)
			save(id, c, function(): { [string]: any }?
				local v = view()
				if not editable(id, c) or is_hidden(m, v) ~= on or (not on and (is_default(m, v) or visible_count(rows, v) <= 1)) then
					shown:set(not is_hidden(m, v))
					return nil
				end
				return { hidden = if on then { remove = { mid } } else { add = { mid } } }
			end, function(code: string?, field: string?)
				if code then
					toast.show { title = error_text(code, field), tone = "danger" }
				else
					hidden.apply_catalog(id, mid, not on, c.shown_device())
					hidden.forget_id(id, mid, c.shown_device())
				end
			end)
		end,
	}
	local star = ds.IconButton {
		icon = function(): Icon.Name
			return if favorite_on() then "star-bold" else "star"
		end,
		label = function()
			return ui.t(if favorite_on() then "settings.providers.models.unstar" else "settings.providers.models.star", { name = m.label }):get()
		end,
		size = "sm",
		tone = "quiet",
		disabled = function(): boolean
			return not editable(id, c) or not favorites_supported(view())
		end,
		on_click = function()
			if not editable(id, c) or not favorites_supported(view()) then
				return
			end
			hold_row(held, m, view())
			local mid = model_id(value)
			local want = not favorite_on()
			save(id, c, function(): { [string]: any }?
				local v = view()
				if not editable(id, c) or is_favorite(m, v) == want then
					return nil
				end
				return { favorite = { { id = mid, favorite = want } } }
			end, function(code: string?, field: string?)
				if code then
					toast.show { title = error_text(code, field), tone = "danger" }
				else
					favorite_migration.forget_id(id, mid, c.shown_device())
				end
			end)
		end,
	}
	local function label_now(): string
		return now:get().label or m.label
	end
	local function step(icon: Icon.Name, key: string, by: number): Node
		return ds.IconButton {
			icon = icon,
			label = function(): string
				return ui.t(key, { name = label_now() }):get()
			end,
			size = "sm",
			tone = "quiet",
			disabled = function(): boolean
				if m.missing == true or not editable(id, c) or query(id):get() ~= "" then
					return true
				end
				local first, last = nil, nil
				for _, row in rows:get() do
					if row.missing ~= true then
						if first == nil then
							first = row
						end
						last = row
					end
				end
				return (by < 0 and first ~= nil and first.value == value) or (by > 0 and last ~= nil and last.value == value)
			end,
			on_click = function()
				move(id, c, rows, value, by)
			end,
		}
	end
	local editing = ui.state(`settings_agent_model_edit_{id}_{device_id(c.shown_device())}_{value}`, false)
	local edit: Node? = nil
	if m.custom then
		edit = ds.IconButton {
			icon = function(): Icon.Name
				return if editing:get() then "close" else "pen"
			end,
			label = function(): string
				local key = if editing:get()
					then "settings.providers.models.close_custom_editor"
					else "settings.providers.models.edit_custom"
				return ui.t(key, { name = label_now() }):get()
			end,
			size = "sm",
			tone = "quiet",
			disabled = function(): boolean
				return not editable(id, c)
			end,
			on_click = function()
				if editable(id, c) then
					editing:toggle()
				end
			end,
		}
	end
	local control = ui.row {
		gap = "$space.1",
		items = "center",
		star,
		if m.missing then nil else step("arrow-up", "settings.providers.models.move_up", -1),
		if m.missing then nil else step("arrow-down", "settings.providers.models.move_down", 1),
		edit,
		if m.custom
			then ds.IconButton {
				icon = "trash-bin-minimalistic",
				label = function(): string
					return ui.t("settings.providers.models.remove_custom", { name = label_now() }):get()
				end,
				size = "sm",
				tone = "quiet",
				disabled = function(): boolean
					return not editable(id, c)
				end,
				on_click = function()
					save(id, c, function(): { [string]: any }?
						return if editable(id, c) then { custom = { remove = { model_id(value) } } } else nil
					end, function(code: string?, field: string?)
						if code then
							toast.show { title = error_text(code, field), tone = "danger" }
						else
							favorite_migration.forget_id(id, model_id(value), c.shown_device())
							hidden.forget_id(id, model_id(value), c.shown_device())
							custom_changed(id, c)
						end
					end)
				end,
			}
			else switch,
	}
	return ui.column {
		w_full = true,
		ds.Settings.Row {
			label = label_now,
			badge = if m.custom
				then ds.Badge { ui.t("settings.providers.models.custom"), size = "sm" }
				elseif m.legacy then ds.Badge { ui.t("settings.providers.models.older"), size = "sm" }
				elseif m.badge == "new" then ds.Badge { ui.t("settings.providers.models.new"), size = "sm", tone = "accent" }
				else nil,
			description = function(): string
				local v = view()
				local text = ""
				if is_default(m, v) then
					text = ui.t("settings.providers.models.default_stays"):get()
				elseif last_visible(m, v, counts) and not m.custom then
					text = ui.t("settings.providers.models.last_stays"):get()
				else
					local d = now:get().description
					text = if type(d) == "string" then d else ""
				end
				if m.missing ~= true then
					local hints: { string } = {}
					if has_fast(m) then
						table.insert(hints, ui.t("settings.providers.models.fast_mode"):get())
					end
					if m.custom ~= true and model_id(m.value) ~= "default" and model_id(m.value) ~= "auto" and not has_reasoning(m) and counts:get().any_reasoning == true then
						table.insert(hints, ui.t("settings.providers.models.no_reasoning"):get())
					end
					if #hints > 0 then
						local suffix = table.concat(hints, " · ")
						return if text == "" then suffix else `{text} · {suffix}`
					end
				end
				return text
			end,
			control = control,
		},
		if m.custom then custom_editor(id, c, model_id(value), editing) else nil,
	}
end

local function choose_all(id: string, c: Context, rows: any)
	local touched: { string } = {}
	local touched_hidden = false
	save(id, c, function(): { [string]: any }?
		touched = {}
		local view = view_of(id, c)
		local list = rows:peek()
		if #list == 0 or not view or not editable(id, c) then
			return nil
		end
		local shown: { string } = {}
		local hide: { string } = {}
		for _, m in list do
			if m.missing ~= true and is_hidden(m, view) then
				table.insert(shown, model_id(m.value))
			end
		end
		if #shown > 0 then
			touched = shown
			touched_hidden = false
			return { hidden = { remove = shown } }
		end
		local first = nil
		for _, m in list do
			if m.missing ~= true then
				first = m
				break
			end
		end
		if not first then
			return nil
		end
		local keep = first.value
		for _, flag in { "default", "user_default" } do
			for _, m in list do
				if m.missing ~= true and ((flag == "user_default" and is_default(m, view)) or (flag == "default" and m.default == true)) then
					keep = m.value
					break
				end
			end
		end
		for _, m in list do
			if m.missing ~= true and m.value ~= keep and not m.custom then
				table.insert(hide, model_id(m.value))
			end
		end
		if #hide == 0 then
			return nil
		end
		touched = hide
		touched_hidden = true
		return { hidden = { add = hide } }
	end, function(code: string?, field: string?)
		if code then
			toast.show { title = error_text(code, field), tone = "danger" }
		else
			for _, mid in touched do
				hidden.apply_catalog(id, mid, touched_hidden, c.shown_device())
				hidden.forget_id(id, mid, c.shown_device())
			end
		end
	end)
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
					if m.missing ~= true and not is_hidden(m, v) then
						table.insert(out, { value = model_id(m.value), label = m.label })
					end
				end
				return out
			end,
			on_change = function(v: string)
				save(id, c, function(): { [string]: any }?
					return if editable(id, c) then { default = v } else nil
				end)
			end,
		},
	}
end

local function add_custom(id: string, c: Context, rows: any)
	if not editable(id, c) then
		return
	end
	local text = trimmed(custom_text(id):peek())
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
	save(id, c, function(): { [string]: any }?
		return if editable(id, c) then { custom = { put = { { id = text } } } } else nil
	end, function(code: string?, field: string?)
		if not code then
			custom_changed(id, c)
		end
		if trimmed(custom_text(id):peek()) ~= text then
			return
		end
		if code then
			custom_error(id):set(error_text(code, field))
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
				disabled = function(): boolean
					return not editable(id, c)
				end,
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
					load_prefs(id, c, device_id(c.shown_device()), hidden.moved:peek() + favorite_migration.moved:peek())
				end,
			}),
		}
	end)
end

local function file_notice(id: string, c: Context): string
	local v = view_of(id, c)
	local file = if v then v.file else nil
	if file == "newer" or file == "unreadable" or file == "reset" then
		return ui.t(`settings.providers.models.file_{file}`):get()
	end
	return ""
end

local function file_note(id: string, c: Context): Node
	return ui.show(function(): boolean
		return file_notice(id, c) ~= ""
	end, function(): Node
		return ui.div {
			px = ds.Settings.inset(),
			ds.Hint {
				function(): string
					return file_notice(id, c)
				end,
			},
		}
	end)
end

local function custom_section(id: string, c: Context, rows: any): Node
	return ui.show(function(): boolean
		local v = view_of(id, c)
		return v ~= nil and v.customSupported == true
	end, function(): Node
		return custom_row(id, c, rows)
	end)
end

local function update_required_list(id: string, catalog: any): { any }
	local out: { any } = {}
	for _, m in (catalog:get() :: any).update_required or {} do
		if type(m) == "table" and m.harness == id and type(m.label) == "string" then
			table.insert(out, m)
		end
	end
	return out
end

local function update_required_section(id: string, c: Context, catalog: any): Node
	return ui.show(function(): boolean
		return #update_required_list(id, catalog) > 0
	end, function(): Node
		local rows: { any } = {}
		for _, m in update_required_list(id, catalog) do
			table.insert(rows, ds.Settings.Row {
				label = m.label,
				badge = ds.Badge { ui.t("settings.providers.models.update_required"), size = "sm", tone = "warning" },
				description = ui.t("settings.providers.models.update_needed", { version = m.min_cli or "" }),
				control = ds.Button {
					ui.t("settings.providers.models.update_agent"),
					tone = "secondary",
					size = "sm",
					on_click = function()
						host.call("agents.update", { id = id, device = c.shown_device() }):after(function() end, function(err: any)
							toast.show {
								title = ui.t("settings.providers.couldnt_update", { name = id }):get(),
								body = if type(err) == "table" and err.message == "offline"
									then ui.t("settings.providers.cant_reach", { device = c.device_name() }):get()
									else ui.t("settings.providers.try_later"):get(),
								tone = "danger",
							}
						end)
					end,
				},
			})
		end
		return ds.Settings.Section {
			title = ui.t("settings.providers.models.update_required_title"),
			description = ui.t("settings.providers.models.update_required_note"),
			table.unpack(rows),
		}
	end)
end

local function refresh_button(id: string, c: Context): Node
	return ds.Button {
		ui.t("settings.providers.models.refresh"),
		tone = "secondary",
		size = "sm",
		disabled = function(): boolean
			return refreshing(id):get()
		end,
		on_click = function()
			load(id, c, device_id(c.shown_device()), true)
		end,
	}
end

local function head(id: string, c: Context, rows: any, counts: any, held: any, catalog: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		prefs_note(id, c),
		file_note(id, c),
		update_required_section(id, c, catalog),
		default_select(id, c, rows),
		custom_section(id, c, rows),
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
			quiet(function(): string
				local n = counts:get()
				return ui.t("settings.providers.models.count_summary", { total = n.total, favorites = n.favorites, hidden = n.hidden }):get()
			end),
			ui.div { grow = 1 },
			refresh_button(id, c),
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
					held:set({})
					choose_all(id, c, rows)
				end,
			},
		},
	}
end

local function list_body(id: string, c: Context, rows: any, counts: any, filtered: any, grouped: any, held: any, catalog: any): Node
	local function section(title: string, list: any): Node
		return ui.show(function(): boolean
			return #list:get() > 0
		end, function(): Node
			return ds.Settings.Section {
				title = ui.t(`settings.providers.models.group_{title}`),
				ds.Settings.Each(list, function(m: any, _i: number, now: State<any>): Node
					return model_row(id, c, rows, m, now, counts, held)
				end, { key = by_value }),
			}
		end)
	end
	return ui.column {
		w_full = true,
		gap = "$space.3",
		head(id, c, rows, counts, held, catalog),
		ui.column {
			w_full = true,
			gap = "$space.3",
			section("favorites", grouped.favorites),
			section("all", grouped.all),
			section("hidden", grouped.hidden),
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

local function empty(id: string, c: Context, rows: any, catalog: any): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		prefs_note(id, c),
		file_note(id, c),
		update_required_section(id, c, catalog),
		custom_section(id, c, rows),
		ui.row {
			w_full = true,
			px = ds.Settings.inset(),
			items = "center",
			gap = "$space.3",
			quiet(ui.t("settings.providers.models.empty")),
			ui.div { grow = 1 },
			refresh_button(id, c),
		},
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
		own(id):set({ state = "idle", device = last.device, models = last.models, update_required = last.update_required or {} })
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
		return { state = "loading", device = device, models = {}, update_required = {} }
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
		local moved = hidden.moved:get() + favorite_migration.moved:get()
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
	local held = ui.state(`settings_agent_models_held_{id}`, {} :: { [string]: string })
	local held_device = ui.state(`settings_agent_models_held_device_{id}`, "" :: string)
	ui.effect(function()
		local device = device_id(c.shown_device())
		if held_device:peek() ~= device then
			held_device:set(device)
			if next(held:peek()) ~= nil then
				held:set({})
			end
		end
	end)
	local counts = ui.computed(function(): any
		local view = view_of(id, c)
		local total, visible, favorites = 0, 0, 0
		local any_reasoning = false
		for _, m in rows:get() do
			if m.missing ~= true then
				total += 1
				if not is_hidden(m, view) then
					visible += 1
				end
				if has_reasoning(m) then
					any_reasoning = true
				end
			end
			if is_favorite(m, view) then
				favorites += 1
			end
		end
		return { total = total, visible = visible, hidden = total - visible, favorites = favorites, any_reasoning = any_reasoning }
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
	local function group_rows(name: string): any
		return ui.computed(function(): { any }
			local view = view_of(id, c)
			local out = {}
			for _, m in filtered:get() do
				if display_group(m, view, held) == name then
					table.insert(out, m)
				end
			end
			return out
		end)
	end
	local grouped = { favorites = group_rows("favorites"), all = group_rows("all"), hidden = group_rows("hidden") }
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
			return empty(id, c, rows, catalog)
		end
		return list_body(id, c, rows, counts, filtered, grouped, held, catalog)
	end
	return ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end

return M
