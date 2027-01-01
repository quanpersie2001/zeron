-- Settings → Harnesses → an agent's Models tab: which of its models the pickers offer on the shown device, which one new chats start on, custom models and their order

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local search_card = require("@ds/search_card")
local Icon = require("@ds/icon")
local Menu = require("@ds/menu")
local store = require("@app/screens/chat/store")
local agents = require("@account/agents")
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
local loaded_after: { [string]: number } = {}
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
	local function current(): boolean
		if active[id] ~= mine then
			return false
		end
		active[id] = nil
		refreshing(id):set(false)
		return device_id(c.shown_device()) == device
	end
	host.call("settings.engine", { method = "ListModels", params = c.engine_params(params) }):after(function(v: any)
		if current() then
			into:set({ state = "ready", device = device, models = model_rows(id, v), update_required = update_rows(id, v) })
		end
	end, function()
		if current() then
			into:set({ state = "failed", device = device, models = kept, update_required = kept_updates })
		end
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
	return not m.missing and not is_hidden(m, view) and counts:get().visible == 1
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

local function by_value(m: any): string
	return m.value
end

local function editable(id: string, c: Context): boolean
	local v = view_of(id, c)
	return v ~= nil
end

local function custom_changed(id: string, c: Context)
	if not shared_catalog(id, c.shown_device(), store.catalog:peek()) then
		load(id, c, device_id(c.shown_device()))
	end
end

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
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
		local entry = custom_entry(view_of(id, c), mid)
		if not entry then
			return nil
		end
		local put: { [string]: any } = { id = entry.id, label = entry.label }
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

local function custom_editor(id: string, c: Context, mid: string): Node
	local device = device_id(c.shown_device())
	local function saved_label(): string
		local entry = custom_entry(view_of(id, c), mid)
		return if entry and type(entry.label) == "string" then entry.label else ""
	end
	local label_text = ui.state(`settings_agent_model_label_{id}_{device}_{mid}`, saved_label())
	local label_error = ui.state(`settings_agent_model_label_error_{id}_{device}_{mid}`, "")
	local label_focused = ui.use_state(false)
	local label_dirty = ui.state(`settings_agent_model_label_dirty_{id}_{device}_{mid}`, false)
	ui.effect(function()
		local saved = saved_label()
		if label_text:get() == saved then
			label_dirty:set(false)
		elseif not label_focused:get() and not label_dirty:get() then
			label_text:set(saved)
		end
	end)
	local function commit_label(text: string)
		local want = trimmed(text)
		label_text:set(want)
		if want == saved_label() then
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
			ds.Hint { ui.t(title) },
			ui.each(presets, function(preset: any): Node
				return preset_checkbox(kind, preset)
			end, {
				key = function(preset: any): string
					return preset.id
				end,
				gap = "$space.2",
				w_full = true,
			}),
		})
	end
	local label = ui.t("settings.providers.models.custom_display_name")
	return ds.Settings.Row {
		label = label,
		stacked = true,
		control = ui.column {
			w_full = true,
			gap = "$space.3",
			ui.row {
				w_full = true,
				items = "start",
				gap = "$space.2",
				ds.TextField {
					value = label_text,
					name = label,
					placeholder = mid,
					grow = 1,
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
				ds.Button {
					ui.t("settings.providers.models.save_display_name"),
					tone = "secondary",
					disabled = function(): boolean
						return not editable(id, c) or trimmed(label_text:get()) == saved_label()
					end,
					on_click = function()
						commit_label(label_text:peek())
					end,
				},
			},
			ui.show(any_presets, ds.Hint { ui.t("settings.providers.models.custom_presets_note") }),
			preset_section("efforts", effort_presets, "settings.providers.models.custom_efforts"),
			preset_section("options", option_presets, "settings.providers.models.custom_options"),
		},
	}
end

local function move(id: string, c: Context, rows: any, value: string, by: number, show_hidden: boolean)
	save(id, c, function(): { [string]: any }?
		local view = view_of(id, c)
		if not view then
			return nil
		end
		local placed: { [string]: boolean } = {}
		for _, mid in if type(view.order) == "table" then view.order else {} do
			placed[mid] = true
		end
		-- Swap only visible neighbours of the same rank, preserving the saved
		-- positions of filtered models and the other side of the star boundary.
		local starred = has(view.favorites, model_id(value))
		local slots: { number } = {}
		local ids: { string } = {}
		local at, last_placed = nil, 0
		for _, m in rows:peek() do
			if m.missing ~= true then
				local mid = model_id(m.value)
				table.insert(ids, mid)
				if is_favorite(m, view) == starred and (show_hidden or not is_hidden(m, view)) then
					table.insert(slots, #ids)
					if m.value == value then
						at = #slots
					end
				end
				if placed[mid] then
					last_placed = #ids
				end
			end
		end
		if not at or not slots[at + by] then
			return nil
		end
		local from, to = slots[at], slots[at + by]
		ids[from], ids[to] = ids[to], ids[from]
		return { order = table.move(ids, 1, math.max(from, to, last_placed), 1, {}) }
	end)
end

local function model_row(id: string, c: Context, rows: any, m: any, now: State<any>, counts: any, show_hidden: State<boolean>): Node
	local value, mid = m.value, model_id(m.value)
	local function view(): any?
		return view_of(id, c)
	end
	local function label_now(): string
		return now:get().label or m.label
	end
	local function disabled(): boolean
		return view() == nil
	end
	local function favorite_on(): boolean
		return is_favorite(m, view())
	end
	local shown = ui.state(`settings_agent_model_shown_{value}`, not is_hidden(m, view()))
	if not m.custom then
		ui.effect(function() shown:set(not is_hidden(m, view())) end)
	end
	local switch = if m.custom then nil else ds.Switch {
		value = shown,
		label = ui.t("settings.providers.models.show_in_picker", { name = label_now }),
		disabled = function(): boolean
			local v = view()
			return m.missing == true or disabled() or is_default(m, v) or last_visible(m, v, counts)
		end,
		on_change = function(on: boolean)
			local prefs_now = view()
			if not prefs_now or (not on and (last_visible(m, prefs_now, counts) or is_default(m, prefs_now))) then
				shown:set(not is_hidden(m, prefs_now))
				return
			end
			save(id, c, function(): { [string]: any }?
				local v = view()
				if not v or is_hidden(m, v) ~= on or (not on and (is_default(m, v) or visible_count(rows, v) <= 1)) then
					shown:set(not is_hidden(m, v))
					return nil
				end
				return { hidden = if on then { remove = { mid } } else { add = { mid } } }
			end, function(code: string?, field: string?)
				if code then
					toast.show { title = error_text(code, field), tone = "danger" }
				else
					hidden.apply_catalog(id, mid, not on, c.shown_device())
				end
			end)
		end,
	}
	local star = ds.IconButton {
		icon = function(): Icon.Name
			return if favorite_on() then "star-bold" else "star"
		end,
		label = function()
			return ui.t(if favorite_on() then "settings.providers.models.unstar" else "settings.providers.models.star", { name = label_now() }):get()
		end,
		disabled = function(): boolean
			return not favorites_supported(view())
		end,
		on_click = function()
			if not favorites_supported(view()) then
				return
			end
			local want = not favorite_on()
			save(id, c, function(): { [string]: any }?
				local v = view()
				if not favorites_supported(v) or is_favorite(m, v) == want then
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
	local function step(icon: Icon.Name, key: string, by: number): Node
		return ds.IconButton {
			icon = icon,
			label = ui.t(key, { name = label_now }),
			disabled = function(): boolean
				local n = counts:get()
				local edge = if by < 0 then n.first else n.last
				return disabled() or query(id):get() ~= "" or value == edge[if favorite_on() then "starred" else "other"]
			end,
			on_click = function()
				move(id, c, rows, value, by, show_hidden:peek())
			end,
		}
	end
	local edit, editor
	if m.custom then
		local editing = ui.state(`settings_agent_model_edit_{id}_{device_id(c.shown_device())}_{value}`, false)
		edit = ds.IconButton {
			icon = function(): Icon.Name
				return if editing:get() then "close" else "pen"
			end,
			label = function(): string
				local key = if editing:get() then "settings.providers.models.close_custom_editor" else "settings.providers.models.edit_custom"
				return ui.t(key, { name = label_now() }):get()
			end,
			disabled = disabled,
			on_click = function()
				editing:toggle()
			end,
		}
		editor = ui.show(function(): boolean
			return editing:get() and custom_entry(view(), mid) ~= nil
		end, function(): Node
			return ui.column {
				w_full = true,
				(ds.Settings.Rule or search_card.Rule)(),
				custom_editor(id, c, mid),
			}
		end)
	end
	local control = ui.row {
		shrink = 0,
		gap = "$space.2",
		items = "center",
		star,
		if not m.missing then step("arrow-up", "settings.providers.models.move_up", -1) else nil,
		if not m.missing then step("arrow-down", "settings.providers.models.move_down", 1) else nil,
		edit,
		if m.custom
			then ds.IconButton {
				icon = "trash-bin-minimalistic",
				label = ui.t("settings.providers.models.remove_custom", { name = label_now }),
				tone = "danger",
				disabled = disabled,
				on_click = function()
					save(id, c, function(): { [string]: any }?
						return if not disabled() then { custom = { remove = { mid } } } else nil
					end, function(code: string?, field: string?)
						if code then
							toast.show { title = error_text(code, field), tone = "danger" }
						else
							favorite_migration.forget_id(id, mid, c.shown_device())
							custom_changed(id, c)
						end
					end)
				end,
			}
			-- Align the arrows with custom rows, where edit and remove replace the switch.
			else ui.row { pl = "$space.4", switch },
	}
	return ui.column {
		w_full = true,
		opacity = function()
			return if is_hidden(m, view()) then "$zeron.disabled" else 1
		end,
		ds.Settings.Row {
			label = label_now,
			truncate = true,
			badge = if m.custom
				then ds.Badge { ui.t("settings.providers.models.custom"), size = "sm" }
				elseif m.legacy then ds.Badge { ui.t("settings.providers.models.older"), size = "sm" }
				elseif m.badge == "new" then ds.Badge { ui.t("settings.providers.models.new"), size = "sm", tone = "accent" }
				else nil,
			detail = function(): string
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
					if has_fast(now:get()) then
						table.insert(hints, ui.t("settings.providers.models.fast_mode"):get())
					end
					if m.custom ~= true and mid ~= "default" and mid ~= "auto" and not has_reasoning(now:get()) and counts:get().any_reasoning == true then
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
		editor,
	}
end

local function visibility_menu(id: string, c: Context, counts: any): Node
	local open = ui.use_state(false)
	local function item(hide: boolean): Node
		local key = if hide then "to_hide" else "to_show"
		local function choose()
			open:set(false)
			local touched: { string } = {}
			save(id, c, function()
				touched = counts:peek()[key]
				return if #touched > 0 then { hidden = if hide then { add = touched } else { remove = touched } } else nil
			end, function(code: string?, field: string?)
				if code then
					toast.show { title = error_text(code, field), tone = "danger" }
					return
				end
				local changes = {}
				for _, mid in touched do
					changes[`{id}/{mid}`] = hide
				end
				writes.apply_catalog(id, c.shown_device(), "hidden", changes)
			end)
		end
		local function row(disabled: boolean): Node
			return Menu.Row {
				icon = if hide then "eye-closed" else "eye",
				label = ui.t(if hide then "settings.providers.models.hide_all" else "settings.providers.models.show_all"),
				role = "menuitem",
				disabled = disabled,
				on_click = choose,
			}
		end
		return ui.show(function()
			return #counts:get()[key] > 0
		end, row(false), row(true))
	end
	return ui.menu(Menu.panel {
		open = open,
		anchor = ds.IconButton {
			icon = "more-horizontal",
			label = ui.t("settings.providers.models.more"),
			size = "sm",
			tone = "quiet",
			on_click = function()
				open:toggle()
			end,
		},
		placement = { side = "bottom", align = "end", offset = 4 },
		w = 200,
		Menu.Group { item(false), item(true) },
	})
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

local function footer(id: string, c: Context, rows: any): Node
	local adding = ui.use_state(false)
	local function custom(): boolean
		local v = view_of(id, c)
		return v ~= nil and v.customSupported == true
	end
	local function editor(): Node
		local draft, problem = ui.use_state(""), ui.use_state("")
		local function cancel()
			draft:set("")
			adding:set(false)
		end
		local function add()
			local text = trimmed(draft:peek())
			if text == "" then
				problem:set(error_text("empty"))
				return
			end
			for _, m in rows:peek() do
				if model_id(m.value) == text then
					problem:set(error_text(if m.custom then "duplicate" else "listed"))
					return
				end
			end
			save(id, c, function(): { [string]: any }?
				return if custom() then { custom = { put = { { id = text } } } } else nil
			end, function(code: string?, field: string?)
				if not code then
					custom_changed(id, c)
				end
				if trimmed(draft:peek()) ~= text then
					return
				end
				if code then
					problem:set(error_text(code, field))
				else
					query(id):set(if #rows:peek() > 40 then text else "")
					cancel()
				end
			end)
		end
		return ui.row {
			w_full = true,
			px = "$space.4",
			py = "$space.3",
			gap = "$space.2",
			items = "start",
			ds.TextField {
				value = draft,
				name = ui.t("settings.providers.models.custom_id"),
				placeholder = ui.t("settings.providers.models.custom_id"),
				hint = ui.t("settings.providers.models.custom_note"),
				grow = 1,
				autofocus = true,
				error = function(): string?
					return if problem:get() == "" then nil else problem:get()
				end,
				-- A field commit also fires on blur, including a click on Cancel.
				on_key = function(e)
					if e.key == "Enter" then
						add()
						return true
					elseif e.key == "Escape" then
						cancel()
						return true
					end
					return false
				end,
			},
			ds.Button { ui.t("settings.providers.models.add"), tone = "secondary", on_click = add },
			ds.Button { ui.t("common.cancel"), tone = "ghost", on_click = cancel },
		}
	end
	local later = ds.Settings.Later or search_card.Later
	return later(custom, ui.show(adding, editor, ui.row {
		w_full = true,
		p = "$space.2",
		items = "center",
		ds.Button {
			tone = "ghost",
			size = "sm",
			label = ui.t("settings.providers.models.add_custom"),
			on_click = function()
				adding:set(true)
			end,
			ds.Icon { name = "plus", size = 14 },
			ui.t("settings.providers.models.add_custom"),
		},
	}))
end

local function prefs_note(id: string, c: Context): Node
	local function state(): string
		local now = prefs(id):get()
		return if now.device == device_id(c.shown_device()) then now.state else "loading"
	end
	return ui.show(function()
		return state() == "outdated"
	end, ds.Callout {
		tone = "neutral",
		title = ui.t("settings.providers.runtime.outdated", { device = c.device_name }),
	}, ui.show(function()
		return state() == "failed"
	end, ds.Callout {
		tone = "danger",
		title = ui.t("settings.providers.models.prefs_couldnt_load"),
		action = {
			label = ui.t("common.retry"),
			on_click = function()
				load_prefs(id, c, device_id(c.shown_device()), favorite_migration.moved:peek())
			end,
		},
	}))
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
	local updates = ui.computed(function()
		return update_required_list(id, catalog)
	end)
	local function update()
		host.call("agents.update", { id = id, device = c.shown_device() }):after(function() end, function(err: any)
			toast.show {
				title = ui.t("settings.providers.couldnt_update", { name = id }):get(),
				body = if type(err) == "table" and err.message == "offline"
					then ui.t("settings.providers.cant_reach", { device = c.device_name() }):get()
					else ui.t("settings.providers.try_later"):get(),
				tone = "danger",
			}
		end)
	end
	return ui.show(function()
		return #updates:get() > 0
	end, ds.Settings.Section {
		title = ui.t("settings.providers.models.update_required_title"),
		description = ui.t("settings.providers.models.update_required_note"),
		ds.Settings.Each(updates, function(_m: any, _i: number, now: State<any>): Node
			return ds.Settings.Row {
				label = function()
					return now:get().label
				end,
				badge = ds.Badge { ui.t("settings.providers.models.update_required"), size = "sm", tone = "warning" },
				description = function()
					return ui.t("settings.providers.models.update_needed", { version = now:get().min_cli or "" }):get()
				end,
				control = ds.Button { ui.t("settings.providers.models.update_agent"), tone = "secondary", size = "sm", on_click = update },
			}
		end, { key = by_value }),
	})
end

local function search_actions(id: string, c: Context, counts: any, show_hidden: State<boolean>, refresh: () -> ()): Node
	local refresh_label = ui.t("settings.providers.models.refresh")
	local hidden_count = ui.t("settings.providers.models.hidden_count", { n = function()
		return counts:get().hidden
	end })
	return ui.row {
		shrink = 0,
		items = "center",
		gap = "$space.1",
		ui.show(function()
			return counts:get().hidden > 0
		end, ds.Button {
			role = "checkbox",
			label = hidden_count,
			checked = function()
				return show_hidden:get()
			end,
			tone = "ghost",
			size = "sm",
			on_click = function()
				show_hidden:toggle()
			end,
			ds.Icon { name = function(): Icon.Name
				return if show_hidden:get() then "eye" else "eye-closed"
			end, size = 14 },
			hidden_count,
		}),
		ds.Button {
			icon = true,
			size = "sm",
			tone = "ghost",
			label = refresh_label,
			tooltip = refresh_label,
			busy = refreshing(id),
			on_click = refresh,
			ds.Icon { name = "refresh", size = 16 },
		},
		visibility_menu(id, c, counts),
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
		local changes = agents.launch_changes:get()
		if mine.device == device and loaded_after[id] == changes then
			if mine.state == "ready" or mine.state == "failed" then
				return
			end
			if mine.state == "loading" and active[id] ~= nil then
				return
			end
		end
		loaded_after[id] = changes
		load(id, c, device)
	end)
	ui.effect(function()
		local moved = favorite_migration.moved:get()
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
	local show_hidden = ui.use_state(false)
	local counts = ui.computed(function(): any
		local view = view_of(id, c)
		local visible = 0
		local to_hide, to_show = {}, {}
		local fallback, default, chosen
		local any_reasoning = false
		local first, last = {}, {}
		for _, m in rows:get() do
			if not m.missing then
				local muted = is_hidden(m, view)
				if muted then
					table.insert(to_show, model_id(m.value))
				else
					visible += 1
					local mid = model_id(m.value)
					fallback = fallback or mid
					if m.default then
						default = default or mid
					end
					if view and view.default == mid then
						chosen = mid
					end
					if view and not m.custom then
						table.insert(to_hide, mid)
					end
				end
				if not muted or show_hidden:get() then
					local rank = if is_favorite(m, view) then "starred" else "other"
					first[rank] = first[rank] or m.value
					last[rank] = m.value
				end
				any_reasoning = any_reasoning or has_reasoning(m)
			end
		end
		-- Hide all protects the visible default or first visible model, even
		-- with an active search or a partly hidden catalog.
		local keep = fallback and table.find(to_hide, chosen or default or fallback)
		if keep then
			table.remove(to_hide, keep)
		end
		return {
			visible = visible, hidden = #to_show, to_hide = to_hide, to_show = to_show,
			any_reasoning = any_reasoning, first = first, last = last,
		}
	end)
	ui.effect(function()
		if counts:get().hidden == 0 then
			show_hidden:set(false)
		end
	end)
	local filtered = ui.computed(function(): { any }
		local view = view_of(id, c)
		local q = fold(query(id):get())
		local favorites, rest = {}, {}
		for _, m in rows:get() do
			if (show_hidden:get() or not is_hidden(m, view)) and (q == "" or matches(m, q)) then
				table.insert(if is_favorite(m, view) then favorites else rest, m)
			end
		end
		-- listed() already applied the saved order. Preserve it on each side of the star boundary.
		return table.move(rest, 1, #rest, #favorites + 1, favorites)
	end)
	local function refresh()
		if not refreshing(id):peek() then
			load(id, c, device_id(c.shown_device()), true)
		end
	end
	local function body(k: string): Node
		if k == "failed" then
			return ds.Callout {
				tone = "danger",
				title = ui.t("settings.providers.models.couldnt_load"),
				action = {
					label = ui.t("common.retry"),
					on_click = function()
						load(id, c, device_id(c.shown_device()))
					end,
				},
			}
		end
		return ui.column {
			w_full = true,
			gap = "$space.4",
			ds.Settings.Group { default_select(id, c, rows) },
			search_card.SearchCard {
				-- Inline custom editors grow their row; ancestor lists require fixed heights.
				page_size = 40,
				search = {
					value = query(id),
					placeholder = ui.t("settings.providers.models.search"),
					trail = search_actions(id, c, counts, show_hidden, refresh),
				},
				status = function()
					return catalog:get().state
				end,
				found = filtered,
				key = by_value,
				row = function(m: any, _i: number, now: State<any>): Node
					return model_row(id, c, rows, m, now, counts, show_hidden)
				end,
				none = function(): Node
					return ds.EmptyState { title = ui.t("settings.providers.models.empty"), size = "sm" }
				end,
				footer = footer(id, c, rows),
			},
			ds.Hint { ui.t("settings.providers.models.note"), px = ds.Settings.inset() },
		}
	end
	return ui.column {
		w_full = true,
		gap = "$space.4",
		prefs_note(id, c),
		update_required_section(id, c, catalog),
		ui.presence(function()
			return if catalog:get().state == "failed" then "failed" else `device:{device_id(c.shown_device())}`
		end, body, { w_full = true }),
	}
end

return M
