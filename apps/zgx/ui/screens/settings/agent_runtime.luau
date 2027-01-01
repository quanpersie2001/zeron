-- Settings → Harnesses → an agent's Runtime tab: how Zeron starts it on the chosen device

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local toast = require("@ds/toast")
local agent_env = require("@app/screens/settings/agent_env")
local agent_fields = require("@app/screens/settings/agent_fields")
local agents = require("@account/agents")
local search = require("@app/screens/settings/search")

local M = {}

type Context = {
	shown_device: () -> string?,
	device_name: () -> string,
	engine_params: (params: { [string]: any }) -> { [string]: any },
	current: (id: string) -> boolean,
	remote: (() -> boolean)?,
	on_cloud: (() -> boolean)?,
}

local function device_key(device: string?): string
	return device or "<here>"
end

local function named(name: string, id: string): State<string>
	return ui.state(`settings_agent_runtime_{name}_{id}`, "")
end

local function launch(id: string): State<any>
	return ui.state(`settings_agent_runtime_view_{id}`, nil :: any)
end

local function status(id: string): State<string>
	return ui.state(`settings_agent_runtime_status_{id}`, "loading")
end

local function loaded_device(id: string): State<string>
	return named("device", id)
end

local function reload_ticket(id: string): State<number>
	return ui.state(`settings_agent_runtime_reload_{id}`, 0)
end

local function reload_seen(id: string): State<number>
	return ui.state(`settings_agent_runtime_reload_seen_{id}`, 0)
end

local function binary_warning(id: string): State<boolean>
	return ui.state(`settings_agent_runtime_binary_warning_{id}`, false)
end

-- What is typed, what the engine last answered, and the refusal of the last save.
local function states_for(id: string, name: string): (State<string>, State<string>, State<string>)
	if name == "binary" or name == "args" then
		return named(name, id), named(`{name}_saved`, id), named(`{name}_error`, id)
	end
	return named(`option_{name}`, id), named(`option_saved_{name}`, id), named(`option_error_{name}`, id)
end

-- A field is locked while its save to that device is on the way.
local function saving(id: string, device: string, name: string): State<boolean>
	return ui.state(`settings_agent_runtime_saving_{id}_{device}_{name}`, false)
end

local function locked(id: string, c: Context, name: string): () -> boolean
	return function(): boolean
		return saving(id, device_key(c.shown_device()), name):get()
	end
end

local function option_of(v: any, key: string): any
	if type(v) ~= "table" or type(v.options) ~= "table" then
		return nil
	end
	for _, o in v.options do
		if type(o) == "table" and o.key == key then
			return o
		end
	end
	return nil
end

local function option_value_text(value: any): string
	if type(value) == "boolean" then
		return tostring(value)
	end
	return if type(value) == "string" then value else ""
end

local function field_text(v: any, name: string): string
	if name == "binary" or name == "args" then
		return if type(v) == "table" and type(v[name]) == "string" then v[name] else ""
	end
	local o = option_of(v, name)
	return if o then option_value_text(o.value) else ""
end

local FIELD_NAMES = { "binary", "args", table.unpack(agent_fields.OPTIONS) }

local loads: { [string]: number } = {}
local saves: { [string]: number } = {}

local function on_device(id: string, c: Context, device: string): boolean
	return loaded_device(id):peek() == device and device_key(c.shown_device()) == device
end

local function fresh(id: string, c: Context, device: string): boolean
	return on_device(id, c, device) and c.current(id)
end

local function failure_word(err: any): string
	if type(err) == "table" and type(err.message) == "string" then
		return err.message
	end
	return if type(err) == "string" then err else ""
end

local function save_failed()
	toast.show { title = ui.t("settings.engine.couldnt_save"):get(), tone = "danger" }
end

local function error_text(e: any, extra: { [string]: any }?): string
	local code = if type(e) == "table" then e.code or "" else ""
	local detail = if type(e) == "table" then (e.detail or e.name or "") else ""
	local known = {
		not_absolute = true,
		not_found = true,
		not_executable = true,
		unclosed_quote = true,
		shell_syntax = true,
		not_a_flag = true,
		reserved_flag = true,
		bad_value = true,
		too_long = true,
		couldnt_save = true,
		not_a_number = true,
		out_of_range = true,
		not_a_choice = true,
		unsupported = true,
		not_added = true,
		not_absolute_dir = true,
		dir_not_found = true,
		not_a_dir = true,
		dir_permission_denied = true,
		dir_broken_link = true,
		parent_not_dir = true,
		dir_parent_unreadable = true,
		dir_traversal = true,
		dir_create_failed = true,
		not_offered = true,
	}
	if not known[code] then
		code = "couldnt_save"
	end
	local params: { [string]: any } = if extra then { min = extra.min, max = extra.max } else {}
	params.detail = detail
	return ui.t(`settings.providers.runtime.errors.{code}`, params):get()
end

local function error_for(list: any, name: string): any
	if type(list) ~= "table" then
		return nil
	end
	for _, e in list do
		if type(e) == "table" and e.field == name then
			return e
		end
	end
	return list[1]
end

local function has_warning(list: any, name: string): boolean
	if type(list) ~= "table" then
		return false
	end
	for _, w in list do
		if type(w) == "table" and w.field == name and w.code == "version_unknown" then
			return true
		end
	end
	return false
end

-- Shows the engine's answer. Text typed since (or instead of) `sent` stays.
local function show(id: string, v: any, saved_name: string?, sent: string?)
	launch(id):set(v)
	for _, name in FIELD_NAMES do
		local value, saved, problem = states_for(id, name)
		local text = field_text(v, name)
		if value:peek() == saved:peek() or (name == saved_name and value:peek() == sent) then
			value:set(text)
			problem:set("")
		end
		saved:set(text)
	end
end

local function load(id: string, c: Context, device: string, quiet: boolean?)
	if not quiet then
		status(id):set("loading")
	end
	loads[id] = (loads[id] or 0) + 1
	local ticket, sent = loads[id], saves[id]
	local function late(): boolean
		return loads[id] ~= ticket or not fresh(id, c, device)
	end
	host.call("settings.engine", { method = "GetAgentLaunch", params = c.engine_params({ harness = id }) }):after(function(v: any)
		-- A save sent since answers with a newer view than this one.
		if late() then
			return
		end
		if quiet and saves[id] ~= sent then
			load(id, c, device, true)
			return
		end
		if type(v) ~= "table" or v.supported == false then
			status(id):set("failed")
			return
		end
		show(id, v)
		status(id):set("ready")
	end, function(err: any)
		if not late() then
			status(id):set(if failure_word(err) == "outdated" then "outdated" else "failed")
		end
	end)
end

function M.reload(id: string)
	reload_ticket(id):set(reload_ticket(id):peek() + 1)
end

-- A save whose answer never came: say so, and read what the device holds.
local function lost(id: string, c: Context, device: string, err: any)
	if fresh(id, c, device) and failure_word(err) == "outdated" then
		status(id):set("outdated")
		return
	end
	save_failed()
	M.reload(id)
end

local function env_vars(id: string): { any }
	local v = launch(id):get()
	return if type(v) == "table" and type(v.env) == "table" then v.env else {}
end

local function save(id: string, c: Context, name: string, text: string)
	local device = device_key(c.shown_device())
	local _value, saved, problem = states_for(id, name)
	local busy = saving(id, device, name)
	if busy:peek() or text == saved:peek() then
		return
	end
	local patch: { [string]: any } = {}
	if name == "binary" or name == "args" then
		patch[name] = text
	else
		local o = option_of(launch(id):peek(), name)
		local value: any = text
		if o and o.kind == "switch" and text ~= "" then
			value = text == "true"
		end
		patch.options = { [name] = value }
	end
	busy:set(true)
	saves[id] = (saves[id] or 0) + 1
	host.call("settings.engine", { method = "SetAgentLaunch", params = c.engine_params({ harness = id, patch = patch }) }):after(function(v: any)
		busy:set(false)
		if type(v) == "table" and v.ok == true and type(v.view) == "table" then
			if on_device(id, c, device) then
				-- Only variable saves and loads change the list: this answer may be older than one of those.
				local view = table.clone(v.view)
				view.env = env_vars(id)
				show(id, view, name, text)
				if name == "binary" then
					binary_warning(id):set(has_warning(v.warnings, name))
				end
			end
			return
		end
		local errors = if type(v) == "table" then v.errors else nil
		local message = error_text(error_for(errors, name), option_of(launch(id):peek(), name))
		local value = states_for(id, name)
		local shown = on_device(id, c, device) and value:peek() == text
		if shown then
			problem:set(message)
		end
		if not (shown and c.current(id)) then
			local field = agent_fields.named(name)
			local label = if field then ui.t(field.label):get() else name
			toast.show { title = ui.t("settings.providers.runtime.save_refused", { field = label, error = message }):get(), tone = "danger" }
		end
	end, function(err: any)
		busy:set(false)
		lost(id, c, device, err)
	end)
end

local function env_epoch(id: string): State<number>
	return ui.state(`settings_agent_runtime_env_epoch_{id}`, 0)
end

local function env_error_text(e: any): string
	local code = if type(e) == "table" then e.code or "" else ""
	local name = if type(e) == "table" then (e.name or e.detail or "") else ""
	if code == "not_added" then
		return error_text(e)
	end
	return agent_env.problem_text(code, name) or ui.t("settings.engine.couldnt_save"):get()
end

-- The variable dialog locks itself while it saves, so nothing queues here.
local function save_env(id: string, c: Context, patch: agent_env.Patch): any
	local device = device_key(c.shown_device())
	saves[id] = (saves[id] or 0) + 1
	local call = host.call("settings.engine", { method = "SetAgentLaunch", params = c.engine_params({ harness = id, patch = { env = patch } }) })
	local p = {}
	function p.after(_self: any, ok: (any) -> (), fail: (any) -> ())
		call:after(function(v: any)
			if type(v) == "table" and v.ok == true and type(v.view) == "table" then
				if fresh(id, c, device) then
					local view = table.clone(launch(id):peek() or {})
					view.env = v.view.env
					launch(id):set(view)
				end
				ok(nil)
				return
			end
			local problem = error_for(if type(v) == "table" then v.errors else nil, "env")
			local code = if type(problem) == "table" then problem.code else nil
			if code == "changed" and fresh(id, c, device) then
				M.reload(id)
			end
			ok({ text = env_error_text(problem), code = code })
		end, function(err: any)
			lost(id, c, device, err)
			fail(err)
		end)
	end
	return p
end

local function env_section(id: string, c: Context): Node
	return agent_env.Section {
		key = `{id}|{device_key(c.shown_device())}|{env_epoch(id):peek()}`,
		vars = function(): { any }
			return env_vars(id)
		end,
		save = function(patch: agent_env.Patch): any
			return save_env(id, c, patch)
		end,
	}
end

local function using(id: string): string
	local v = launch(id):get()
	if type(v) == "table" and (v.problem == "not_found" or v.problem == "not_executable") then
		return ""
	end
	local r = if type(v) == "table" then v.resolved else nil
	if type(r) ~= "table" then
		return ""
	end
	local parts = {}
	if type(r.path) == "string" and r.path ~= "" then
		table.insert(parts, r.path)
	end
	if type(r.version) == "string" and r.version ~= "" then
		table.insert(parts, r.version)
	end
	return if #parts > 0 then ui.t("settings.providers.runtime.using", { what = table.concat(parts, " · ") }):get() else ""
end

local ARGS_AFTER_ZERON = { fx = true, hermes = true, devin = true, grok = true, muse = true, opencode = true }
local EXAMPLES = { ["claude-code"] = "claude", codex = "codex", pi = "pi", devin = "devin", opencode = "opencode" }

local function description(id: string, f: agent_fields.Field): Message?
	local own = string.sub(id, 1, 8) == "acp.own."
	if f.name == "binary" and string.sub(id, 1, 4) == "acp." then
		return ui.t(if own then "settings.providers.runtime.binary_own" else "settings.providers.runtime.binary_registry")
	elseif f.name == "args" then
		if own then
			return ui.t("settings.providers.runtime.args_own")
		elseif ARGS_AFTER_ZERON[id] then
			return ui.t("settings.providers.runtime.args_after")
		end
	elseif f.name == "config_dir" and (id == "opencode" or id == "muse") then
		return ui.t(`settings.providers.runtime.options.config_dir.{id}_description`)
	end
	return if f.description then ui.t(f.description) else nil
end

local function field_control(id: string, c: Context, f: agent_fields.Field, kind: string): Node
	local name = f.name
	local value, saved, refusal = states_for(id, name)
	local disabled = locked(id, c, name)
	ui.effect(function()
		if refusal:get() ~= "" and value:get() == saved:get() then
			refusal:set("")
		end
	end)
	local function error(): string?
		if refusal:get() ~= "" then
			return refusal:get()
		end
		local v = launch(id):get()
		if not v then
			return nil
		elseif name == "binary" then
			if value:get() == saved:get() and (v.problem == "not_found" or v.problem == "not_executable") then
				return error_text({ code = v.problem })
			end
		elseif name == "args" then
			return if type(v.argsProblem) == "table" then error_text(v.argsProblem) else nil
		else
			local o = option_of(v, name)
			if o and type(o.problem) == "string" and (o.problem ~= "not_offered" or type(o.choices) == "table") then
				return error_text({ code = o.problem }, o)
			end
		end
		return nil
	end
	local function commit(text: string)
		save(id, c, name, text)
	end
	local function blur()
		commit(value:peek())
	end
	if name == "args" then
		return ds.TextArea {
			value = value,
			disabled = disabled,
			name = ui.t(f.label),
			placeholder = ui.t(`settings.providers.runtime.args_placeholder_{EXAMPLES[id] or "other"}`),
			rows = 1,
			max_rows = 4,
			w_full = true,
			error = error,
			on_blur = blur,
		}
	elseif kind == "select" then
		return ds.Select {
			value = value,
			disabled = disabled,
			name = ui.t(f.label),
			options = function(): { any }
				local now = option_of(launch(id):get(), name) or {}
				local choices = { { value = "", label = ui.t(f.placeholder or f.label) } }
				for _, choice in (if type(now.choices) == "table" then now.choices else {}) do
					if type(choice) == "table" then
						table.insert(choices, { value = choice.value, label = choice.label })
					else
						table.insert(choices, { value = choice, label = choice })
					end
				end
				local current = option_value_text(now.value)
				if type(now.choices) ~= "table" and current ~= "" then
					table.insert(choices, { value = current, label = current })
				end
				return choices
			end,
			error = error,
			on_change = commit,
		}
	elseif kind == "switch" then
		local on = ui.use_state(false)
		ui.effect(function()
			on:set(value:get() == "true")
		end)
		return ds.Switch {
			value = on,
			disabled = disabled,
			label = ui.t(f.label),
			on_change = function(next: boolean)
				value:set(tostring(next))
				commit(tostring(next))
			end,
		}
	end
	return ds.TextField {
		value = value,
		disabled = disabled,
		name = ui.t(f.label),
		placeholder = if f.placeholder then ui.t(f.placeholder) else nil,
		clearable = true,
		w = if name == "auto_compact_window" then 180 else nil,
		w_full = name ~= "auto_compact_window",
		error = error,
		on_commit = commit,
		on_clear = function()
			commit("")
		end,
		on_blur = blur,
	}
end

local function field_row(id: string, c: Context, f: agent_fields.Field): Node
	local option = option_of(launch(id):peek(), f.name)
	local kind = if option then option.kind else "text"
	local control = field_control(id, c, f, kind)
	if f.name == "binary" then
		control = ui.column {
			w_full = true,
			gap = "$zeron.space.tight",
			control,
			ui.show(function()
				return using(id) ~= ""
			end, ds.Hint { function()
				return using(id)
			end }),
			ui.show(function()
				return binary_warning(id):get()
			end, ds.Hint { ui.t("settings.providers.runtime.saved_version_unknown") }),
		}
	end
	return search.anchor(f.key, ds.Settings.Row {
		label = ui.t(f.label),
		description = description(id, f),
		stacked = kind == "text" and f.name ~= "auto_compact_window",
		control = control,
	})
end

local function notes(id: string, c: Context, has_env: boolean): Node
	return ui.column {
		w_full = true,
		px = ds.Settings.inset(),
		gap = "$space.1",
		ds.Hint { ui.t("settings.providers.runtime.applies") },
		if has_env then ds.Hint { ui.t("settings.providers.runtime.precedence") } else nil,
		if id == "claude-code" then ds.Hint { ui.t("settings.providers.runtime.claude_settings") } else nil,
		ui.show(function(): boolean
			return c.remote ~= nil and c.remote()
		end, ds.Hint { function(): string
			return ui.t("settings.providers.runtime.sent", { device = c.device_name() }):get()
		end }),
	}
end

-- A settings file the device couldn't use: what was typed there may not be in force.
local function settings_problem(id: string): any
	local v = launch(id):get()
	return if type(v) == "table" and type(v.settingsProblem) == "table" then v.settingsProblem else nil
end

local function settings_problem_note(id: string): Node
	return ds.Callout {
		tone = "warning",
		title = function(): string
			local p = settings_problem(id)
			if not p then
				return ""
			end
			local kind = if p.kind == "unreadable" then "settings_unreadable" else "settings_set_aside"
			return ui.t(`settings.providers.runtime.{kind}`, { path = p.path }):get()
		end,
	}
end

local function ready(id: string, c: Context): Node
	local shown = agent_fields.of_view(launch(id):peek()) or {}
	local rows = {}
	local env: Node? = nil
	for _, name in shown do
		local f = agent_fields.named(name)
		if f and f.kind == "env" then
			env = search.anchor(f.key, env_section(id, c))
		elseif f then
			table.insert(rows, field_row(id, c, f))
		end
	end
	return ui.column {
		w_full = true,
		gap = "$space.4",
		ui.show(function(): boolean
			return settings_problem(id) ~= nil
		end, settings_problem_note(id)),
		if #rows > 0 then ds.Settings.Group(rows) else nil,
		env,
		notes(id, c, env ~= nil),
	}
end

local function watch(id: string, c: Context)
	ui.effect(function()
		if c.on_cloud and c.on_cloud() then
			return
		end
		local device = device_key(c.shown_device())
		local ticket = reload_ticket(id):get() + agents.launch_changes:get()
		if loaded_device(id):peek() ~= device then
			env_epoch(id):add(1)
			launch(id):set(nil)
			binary_warning(id):set(false)
			for _, name in FIELD_NAMES do
				local value, saved, problem = states_for(id, name)
				value:set("")
				saved:set("")
				problem:set("")
			end
			loaded_device(id):set(device)
			reload_seen(id):set(ticket)
			load(id, c, device)
		elseif reload_seen(id):peek() ~= ticket then
			reload_seen(id):set(ticket)
			load(id, c, device, true)
		end
	end)
end

function M.view(id: string, c: Context): Node
	watch(id, c)
	local function body(kind: string): Node
		if kind == "ready" then
			return ready(id, c)
		elseif kind == "outdated" then
			return ds.Callout {
				tone = "neutral",
				title = function(): string
					return ui.t("settings.providers.runtime.outdated", { device = c.device_name() }):get()
				end,
			}
		elseif kind == "failed" then
			return ds.ProviderCard.Unavailable(function(): string
				return c.device_name()
			end, function()
				load(id, c, device_key(c.shown_device()))
			end)
		end
		return ds.Settings.Group { ds.SkeletonRow {}, ds.SkeletonRow { trail = 40 } }
	end
	return ui.presence(function(): string
		return status(id):get()
	end, body, { w_full = true })
end

return M
