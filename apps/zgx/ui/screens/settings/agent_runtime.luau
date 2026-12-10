-- Settings → Providers → an agent's Runtime tab: how Zeron starts it on the chosen device

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local toast = require("@ds/toast")
local control = require("@ds/control")
local field = require("@ds/field")
local agent_env = require("@app/screens/settings/agent_env")

local M = {}

type Context = {
	shown_device: () -> string?,
	device_name: () -> string,
	engine_params: (params: { [string]: any }) -> { [string]: any },
	current: (id: string) -> boolean,
	remote: (() -> boolean)?,
}

local PAD_Y = 6

local function device_key(device: string?): string
	return device or "<here>"
end

local function launch(id: string): State<any>
	return ui.state(`settings_agent_runtime_view_{id}`, nil :: any)
end

local function status(id: string): State<string>
	return ui.state(`settings_agent_runtime_status_{id}`, "loading")
end

local function loaded_device(id: string): State<string>
	return ui.state(`settings_agent_runtime_device_{id}`, "")
end

local function binary(id: string): State<string>
	return ui.state(`settings_agent_runtime_binary_{id}`, "")
end

local function binary_saved(id: string): State<string>
	return ui.state(`settings_agent_runtime_binary_saved_{id}`, "")
end

local function binary_error(id: string): State<string>
	return ui.state(`settings_agent_runtime_binary_error_{id}`, "")
end

local function binary_warning(id: string): State<boolean>
	return ui.state(`settings_agent_runtime_binary_warning_{id}`, false)
end

local function binary_ticket(id: string): State<number>
	return ui.state(`settings_agent_runtime_binary_ticket_{id}`, 0)
end

local function args(id: string): State<string>
	return ui.state(`settings_agent_runtime_args_{id}`, "")
end

local function args_saved(id: string): State<string>
	return ui.state(`settings_agent_runtime_args_saved_{id}`, "")
end

local function args_error(id: string): State<string>
	return ui.state(`settings_agent_runtime_args_error_{id}`, "")
end

local function args_warning(id: string): State<boolean>
	return ui.state(`settings_agent_runtime_args_warning_{id}`, false)
end

local function args_ticket(id: string): State<number>
	return ui.state(`settings_agent_runtime_args_ticket_{id}`, 0)
end

local function reset(id: string)
	launch(id):set(nil)
	status(id):set("loading")
	binary(id):set("")
	binary_saved(id):set("")
	binary_error(id):set("")
	binary_warning(id):set(false)
	binary_ticket(id):set(0)
	args(id):set("")
	args_saved(id):set("")
	args_error(id):set("")
	args_warning(id):set(false)
	args_ticket(id):set(0)
end

local function fresh(id: string, c: Context, device: string): boolean
	return loaded_device(id):peek() == device and device_key(c.shown_device()) == device and c.current(id)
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

local function mono_input(props: any): Node
	local size = "md"
	local focused = ui.use_state(false)
	local hovered = ui.use_state(false)
	local input_ref = ui.ref()
	local input = ui.input(field.input({
		ref = input_ref,
		value = props.value,
		label = props.name,
		placeholder = props.placeholder,
		font = "$font.mono",
		error = props.error,
		on_commit = props.on_commit,
		on_blur = props.on_blur,
	}, size, focused))
	local box = field.frame {
		size = size,
		focused = focused,
		hovered = hovered,
		error = props.error,
		w_full = true,
		on_click = function()
			local el = input_ref:peek()
			if el then
				el:focus()
			end
		end,
		input,
	}
	return field.wrap {
		error = props.error,
		size = size,
		box = box,
		w_full = true,
	}
end

local function mono_area(props: any): Node
	local size = "md"
	local value = props.value
	local focused = ui.use_state(false)
	local hovered = ui.use_state(false)
	local measure = ui.ref()
	local input_ref = ui.ref()
	local line = ui.theme.get("zeron.field.line") :: number? or 20
	local rows, max_rows = props.rows or 1, props.max_rows or 4
	local height = ui.computed(function(): number
		local h = measure.height or line
		return math.clamp(h, line * rows, line * max_rows) + PAD_Y * 2 + 2
	end)
	local area = ui.textarea(field.input({
		ref = input_ref,
		value = value,
		label = props.name,
		placeholder = props.placeholder,
		error = props.error,
		wrap = true,
		font = "$font.mono",
		line_height = line,
		on_blur = props.on_blur,
	}, size, focused))
	local box = field.frame {
		size = size,
		focused = focused,
		hovered = hovered,
		error = props.error,
		h = ui.tween(height, { duration = 160, ease = "out(3)" }),
		py = "$zeron.space.tight",
		items = "stretch",
		relative = true,
		overflow = "hidden",
		w_full = true,
		on_click = function()
			local el = input_ref:peek()
			if el then
				el:focus()
			end
		end,
		area,
		ui.text {
			ref = measure,
			absolute = true,
			left = control.PAD_PT[size],
			right = control.PAD_PT[size],
			top = 0,
			opacity = 0,
			pointer_events = "none",
			aria_hidden = true,
			wrap = true,
			font = "$font.mono",
			text_size = control.TEXT[size],
			line_height = line,
			function()
				return value:get() .. "\u{200B}"
			end,
		},
	}
	return field.wrap {
		error = props.error,
		size = size,
		box = box,
		w_full = true,
	}
end

local function error_text(e: any): string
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
		too_long = true,
		couldnt_save = true,
	}
	if not known[code] then
		code = "couldnt_save"
	end
	return ui.t(`settings.providers.runtime.errors.{code}`, { detail = detail }):get()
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

local function states_for(id: string, name: string): (State<string>, State<string>, State<string>, State<boolean>, State<number>)
	if name == "binary" then
		return binary(id), binary_saved(id), binary_error(id), binary_warning(id), binary_ticket(id)
	end
	return args(id), args_saved(id), args_error(id), args_warning(id), args_ticket(id)
end

local function apply_view(id: string, name: string, v: any)
	local value, saved, problem, warning, _ticket = states_for(id, name)
	local next = if type(v) == "table" and type(v.view) == "table" then v.view else v
	launch(id):set(next)
	local text = if type(next) == "table" and type(next[name]) == "string" then next[name] else ""
	value:set(text)
	saved:set(text)
	problem:set("")
	warning:set(type(v) == "table" and has_warning(v.warnings, name))
end

local function save(id: string, c: Context, name: string, text: string)
	local device = device_key(c.shown_device())
	local _value, saved, problem, warning, ticket = states_for(id, name)
	if text == saved:peek() then
		return
	end
	ticket:set(ticket:peek() + 1)
	local mine = ticket:peek()
	local patch: { [string]: any } = {}
	patch[name] = text
	host.call("settings.engine", { method = "SetAgentLaunch", params = c.engine_params({ harness = id, patch = patch }) }):after(function(v: any)
		if not fresh(id, c, device) or ticket:peek() ~= mine then
			return
		end
		if type(v) == "table" and v.ok == false then
			problem:set(error_text(error_for(v.errors, name)))
		else
			apply_view(id, name, v)
		end
	end, function(err: any)
		if not fresh(id, c, device) or ticket:peek() ~= mine then
			return
		end
		if failure_word(err) == "outdated" then
			status(id):set("outdated")
		else
			save_failed()
		end
	end)
end

local function save_changed(id: string, c: Context, name: string)
	local value, saved, _problem, _warning, _ticket = states_for(id, name)
	save(id, c, name, value:peek())
end

local function env_epoch(id: string): State<number>
	return ui.state(`settings_agent_runtime_env_epoch_{id}`, 0)
end

local function env_vars(id: string): { any }
	local v = launch(id):get()
	return if type(v) == "table" and type(v.env) == "table" then v.env else {}
end

local function env_error_text(e: any): string
	local code = if type(e) == "table" then e.code or "" else ""
	local name = if type(e) == "table" then (e.name or e.detail or "") else ""
	local known = {
		bad_name = true,
		reserved_name = true,
		use_accounts = true,
		duplicate = true,
		bad_value = true,
		value_needed = true,
		too_many = true,
	}
	if not known[code] then
		return ui.t("settings.engine.couldnt_save"):get()
	end
	return ui.t(`settings.providers.env_vars.errors.{code}`, { name = name }):get()
end

local function save_env(id: string, c: Context, patch: agent_env.Patch): any
	local device = device_key(c.shown_device())
	local reply = host.call("settings.engine", { method = "SetAgentLaunch", params = c.engine_params({ harness = id, patch = { env = patch } }) })
	local p = {}
	function p.after(_self: any, ok: ((any) -> ())?, fail: ((any) -> ())?)
		reply:after(function(v: any)
			if not fresh(id, c, device) then
				return
			end
			if type(v) == "table" and v.ok == false then
				if ok then
					ok({ text = env_error_text(error_for(v.errors, "env")) })
				end
			elseif type(v) == "table" and v.ok == true and type(v.view) == "table" then
				launch(id):set(v.view)
				if ok then
					ok(nil)
				end
			elseif fail then
				fail({ message = "bad_reply" })
			end
		end, function(err: any)
			if not fresh(id, c, device) then
				return
			end
			if failure_word(err) == "outdated" then
				status(id):set("outdated")
			end
			if fail then
				fail(err)
			end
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

local function load(id: string, c: Context, device: string)
	status(id):set("loading")
	host.call("settings.engine", { method = "GetAgentLaunch", params = c.engine_params({ harness = id }) }):after(function(v: any)
		if not fresh(id, c, device) then
			return
		end
		if type(v) ~= "table" or v.supported == false then
			status(id):set("failed")
			return
		end
		launch(id):set(v)
		binary(id):set(if type(v.binary) == "string" then v.binary else "")
		binary_saved(id):set(if type(v.binary) == "string" then v.binary else "")
		binary_error(id):set("")
		binary_warning(id):set(false)
		args(id):set(if type(v.args) == "string" then v.args else "")
		args_saved(id):set(if type(v.args) == "string" then v.args else "")
		args_error(id):set("")
		args_warning(id):set(false)
		status(id):set("ready")
	end, function(err: any)
		if not fresh(id, c, device) then
			return
		end
		status(id):set(if failure_word(err) == "outdated" then "outdated" else "failed")
	end)
end

local function using(id: string): string
	local v = launch(id):get()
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

local function binary_row(id: string, c: Context): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.runtime.binary"),
		stacked = true,
		control = ui.column {
			w_full = true,
			gap = "$zeron.space.tight",
			mono_input {
				value = binary(id),
				name = ui.t("settings.providers.runtime.binary"),
				placeholder = ui.t("settings.providers.runtime.binary_placeholder"),
				error = function(): string?
					local e = binary_error(id):get()
					return if e == "" then nil else e
				end,
				on_commit = function(text: string)
					save(id, c, "binary", text)
				end,
				on_blur = function()
					save_changed(id, c, "binary")
				end,
			},
			ui.show(function(): boolean
				return using(id) ~= ""
			end, function(): Node
				return quiet(function(): string
					return using(id)
				end)
			end),
			ui.show(function(): boolean
				return binary_warning(id):get()
			end, function(): Node
				return quiet(ui.t("settings.providers.runtime.saved_version_unknown"))
			end),
		},
	}
end

local function args_placeholder(id: string): string
	if id == "codex" then
		return ui.t("settings.providers.runtime.args_placeholder_codex"):get()
	elseif id == "pi" then
		return ui.t("settings.providers.runtime.args_placeholder_pi"):get()
	end
	return ui.t("settings.providers.runtime.args_placeholder_claude"):get()
end

local function args_row(id: string, c: Context): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.runtime.args"),
		stacked = true,
		control = ui.column {
			w_full = true,
			gap = "$zeron.space.tight",
			mono_area {
				value = args(id),
				name = ui.t("settings.providers.runtime.args"),
				placeholder = args_placeholder(id),
				rows = 1,
				max_rows = 4,
				error = function(): string?
					local e = args_error(id):get()
					return if e == "" then nil else e
				end,
				on_blur = function()
					save_changed(id, c, "args")
				end,
			},
			ui.show(function(): boolean
				return args_warning(id):get()
			end, function(): Node
				return quiet(ui.t("settings.providers.runtime.saved_version_unknown"))
			end),
		},
	}
end

local function notes(id: string, c: Context): Node
	return ui.column {
		w_full = true,
		px = ds.Settings.inset(),
		gap = "$space.1",
		quiet(ui.t("settings.providers.runtime.applies")),
		ui.show(function(): boolean
			return id == "claude-code"
		end, function(): Node
			return quiet(ui.t("settings.providers.runtime.claude_settings"))
		end),
		ui.show(function(): boolean
			return c.remote ~= nil and c.remote()
		end, function(): Node
			return quiet(function(): string
				return ui.t("settings.providers.runtime.sent", { device = c.device_name() }):get()
			end)
		end),
	}
end

local function ready(id: string, c: Context): Node
	return ui.column {
		w_full = true,
		gap = "$space.3",
		ds.Settings.Group {
			binary_row(id, c),
			args_row(id, c),
		},
		env_section(id, c),
		notes(id, c),
	}
end

function M.view(id: string, c: Context): Node
	ui.effect(function()
		local device = device_key(c.shown_device())
		if loaded_device(id):peek() ~= device then
			env_epoch(id):add(1)
			reset(id)
			loaded_device(id):set(device)
			load(id, c, device)
		end
	end)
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
		return ds.ProviderCard.Loading()
	end
	return ui.presence(function(): string
		return status(id):get()
	end, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end

return M
