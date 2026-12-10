-- Settings → Providers → an agent's Runtime tab: how Zeron starts it on the chosen device

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local toast = require("@ds/toast")
local control = require("@ds/control")
local field = require("@ds/field")
local agent_env = require("@app/screens/settings/agent_env")
local search = require("@app/screens/settings/search")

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

local function reload_ticket(id: string): State<number>
	return ui.state(`settings_agent_runtime_reload_{id}`, 0)
end

local function reload_seen(id: string): State<number>
	return ui.state(`settings_agent_runtime_reload_seen_{id}`, 0)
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

local function binary_problem(id: string): State<string>
	return ui.state(`settings_agent_runtime_binary_problem_{id}`, "")
end

local function binary_problem_for(id: string): State<string>
	return ui.state(`settings_agent_runtime_binary_problem_for_{id}`, "")
end

local function binary_warning(id: string): State<boolean>
	return ui.state(`settings_agent_runtime_binary_warning_{id}`, false)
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

local function field_ticket(id: string, device: string, name: string): State<number>
	return ui.state(`settings_agent_runtime_{name}_ticket_{id}_{device}`, 0)
end

local function field_in_flight(id: string, device: string, name: string): State<number>
	return ui.state(`settings_agent_runtime_{name}_in_flight_{id}_{device}`, 0)
end

local function field_wanted(id: string, device: string, name: string): State<any>
	return ui.state(`settings_agent_runtime_{name}_wanted_{id}_{device}`, nil :: any)
end

local function field_params(id: string, device: string, name: string): State<any>
	return ui.state(`settings_agent_runtime_{name}_params_{id}_{device}`, nil :: any)
end

local function reset(id: string)
	launch(id):set(nil)
	status(id):set("loading")
	binary(id):set("")
	binary_saved(id):set("")
	binary_error(id):set("")
	binary_problem(id):set("")
	binary_problem_for(id):set("")
	binary_warning(id):set(false)
	args(id):set("")
	args_saved(id):set("")
	args_error(id):set("")
end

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

local function states_for(id: string, name: string): (State<string>, State<string>, State<string>)
	if name == "binary" then
		return binary(id), binary_saved(id), binary_error(id)
	end
	return args(id), args_saved(id), args_error(id)
end

local function launch_problem(v: any): string
	local code = if type(v) == "table" then v.problem else nil
	if code == "not_found" or code == "not_executable" then
		return ui.t(`settings.providers.runtime.errors.{code}`):get()
	end
	return ""
end

local function set_launch_problem(id: string, v: any, text: string)
	binary_problem_for(id):set(text)
	binary_problem(id):set(launch_problem(v))
end

local function merge_launch(id: string, name: string, next: any)
	local current = launch(id):peek()
	local merged = if type(current) == "table" then table.clone(current) else {}
	if name == "binary" then
		merged.supported = next.supported
		merged.binary = next.binary
		merged.resolved = next.resolved
		merged.problem = next.problem
	else
		merged.args = next.args
	end
	launch(id):set(merged)
end

local function merge_env(id: string, next: any)
	local current = launch(id):peek()
	local merged = if type(current) == "table" then table.clone(current) else {}
	merged.env = next.env
	launch(id):set(merged)
end

local function apply_view(id: string, name: string, v: any, sent: string)
	local value, saved, problem = states_for(id, name)
	local next = if type(v) == "table" and type(v.view) == "table" then v.view else v
	merge_launch(id, name, next)
	local text = if type(next) == "table" and type(next[name]) == "string" then next[name] else ""
	if value:peek() == sent then
		value:set(text)
	end
	saved:set(text)
	problem:set("")
	if name == "binary" then
		binary_warning(id):set(type(v) == "table" and has_warning(v.warnings, name))
		set_launch_problem(id, next, if type(next) == "table" and type(next.binary) == "string" then next.binary else "")
	end
end

local function field_label(name: string): string
	return ui.t(if name == "binary" then "settings.providers.runtime.binary" else "settings.providers.runtime.args"):get()
end

local function send_field(id: string, c: Context, name: string, device: string, text: string, params: { [string]: any })
	local _value, _saved, problem = states_for(id, name)
	local ticket = field_ticket(id, device, name)
	ticket:set(ticket:peek() + 1)
	local flying = field_in_flight(id, device, name)
	flying:set(flying:peek() + 1)
	local function finished()
		flying:set(math.max(0, flying:peek() - 1))
	end
	local function send_wanted()
		local next_text = field_wanted(id, device, name):peek()
		local next_params = field_params(id, device, name):peek()
		if type(next_text) == "string" and next_text ~= text and type(next_params) == "table" then
			send_field(id, c, name, device, next_text, next_params)
		end
	end
	host.call("settings.engine", { method = "SetAgentLaunch", params = params }):after(function(v: any)
		finished()
		local same_device = on_device(id, c, device)
		if type(v) == "table" and v.ok == false then
			local message = error_text(error_for(v.errors, name))
			if same_device and field_wanted(id, device, name):peek() == text then
				problem:set(message)
			end
			if not fresh(id, c, device) then
				toast.show {
					title = ui.t("settings.providers.runtime.save_refused", { field = field_label(name), error = message }):get(),
					tone = "danger",
				}
			end
		elseif same_device then
			apply_view(id, name, v, text)
		end
		send_wanted()
	end, function(err: any)
		finished()
		if not fresh(id, c, device) then
			save_failed()
		elseif failure_word(err) == "outdated" then
			status(id):set("outdated")
		else
			save_failed()
		end
		send_wanted()
	end)
end

local function save(id: string, c: Context, name: string, text: string)
	local device = device_key(c.shown_device())
	local _value, saved, _problem = states_for(id, name)
	local wanted = field_wanted(id, device, name)
	local last = wanted:peek()
	if last == nil then
		last = saved:peek()
	end
	if text == last then
		return
	end
	local patch: { [string]: any } = {}
	patch[name] = text
	local params = c.engine_params({ harness = id, patch = patch })
	wanted:set(text)
	field_params(id, device, name):set(params)
	if field_in_flight(id, device, name):peek() > 0 then
		return
	end
	send_field(id, c, name, device, text, params)
end

local function save_changed(id: string, c: Context, name: string)
	local value, _saved, _problem = states_for(id, name)
	save(id, c, name, value:peek())
end

local function clear_saved_error(id: string, name: string)
	ui.effect(function()
		local value, saved, problem = states_for(id, name)
		if problem:get() ~= "" and value:get() == saved:get() then
			problem:set("")
		end
	end)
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
		changed = true,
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
	local ticket = field_ticket(id, device, "env")
	ticket:set(ticket:peek() + 1)
	local mine = ticket:peek()
	local params = c.engine_params({ harness = id, patch = { env = patch } })
	local reply = host.call("settings.engine", { method = "SetAgentLaunch", params = params })
	local p = {}
	function p.after(_self: any, ok: ((any) -> ())?, fail: ((any) -> ())?)
		reply:after(function(v: any)
			if type(v) == "table" and v.ok == false then
				local problem = error_for(v.errors, "env")
				if type(problem) == "table" and problem.code == "changed" and fresh(id, c, device) then
					M.reload(id)
				end
				if ok then
					ok({ text = env_error_text(problem) })
				end
			elseif type(v) == "table" and v.ok == true and type(v.view) == "table" then
				if on_device(id, c, device) and ticket:peek() == mine then
					merge_env(id, v.view)
				end
				if ok then
					ok(nil)
				end
			elseif fail then
				fail({ message = "bad_reply" })
			end
		end, function(err: any)
			if fresh(id, c, device) and failure_word(err) == "outdated" then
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

local function quiet_field(id: string, device: string, name: string, text: string, sent_ticket: number)
	local value, saved, problem = states_for(id, name)
	if field_ticket(id, device, name):peek() ~= sent_ticket or field_in_flight(id, device, name):peek() > 0 then
		return
	end
	if value:peek() == saved:peek() then
		value:set(text)
		problem:set("")
	end
	saved:set(text)
	field_wanted(id, device, name):set(text)
	if name == "binary" then
		binary_warning(id):set(false)
	end
end

local function load(id: string, c: Context, device: string, quiet: boolean?)
	if not quiet then
		status(id):set("loading")
	end
	local binary_sent = field_ticket(id, device, "binary"):peek()
	local args_sent = field_ticket(id, device, "args"):peek()
	local env_sent = field_ticket(id, device, "env"):peek()
	host.call("settings.engine", { method = "GetAgentLaunch", params = c.engine_params({ harness = id }) }):after(function(v: any)
		if not fresh(id, c, device) then
			return
		end
		if type(v) ~= "table" or v.supported == false then
			status(id):set("failed")
			return
		end
		local binary_text = if type(v.binary) == "string" then v.binary else ""
		local args_text = if type(v.args) == "string" then v.args else ""
		if quiet then
			if field_ticket(id, device, "binary"):peek() == binary_sent and field_ticket(id, device, "args"):peek() == args_sent and field_ticket(id, device, "env"):peek() == env_sent then
				launch(id):set(v)
				set_launch_problem(id, v, binary_text)
			end
			quiet_field(id, device, "binary", binary_text, binary_sent)
			quiet_field(id, device, "args", args_text, args_sent)
		else
			launch(id):set(v)
			binary(id):set(binary_text)
			binary_saved(id):set(binary_text)
			binary_error(id):set("")
			binary_warning(id):set(false)
			set_launch_problem(id, v, binary_text)
			if field_in_flight(id, device, "binary"):peek() == 0 then
				field_wanted(id, device, "binary"):set(binary_text)
			end
			args(id):set(args_text)
			args_saved(id):set(args_text)
			args_error(id):set("")
			if field_in_flight(id, device, "args"):peek() == 0 then
				field_wanted(id, device, "args"):set(args_text)
			end
		end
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
	clear_saved_error(id, "binary")
	ui.effect(function()
		local text = binary(id):get()
		local message = binary_problem(id):get()
		if message ~= "" and text ~= binary_problem_for(id):get() then
			binary_problem(id):set("")
		end
	end)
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
					if e ~= "" then
						return e
					end
					local problem = binary_problem(id):get()
					return if problem == "" then nil else problem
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

local function args_placeholder(id: string): any
	if id == "codex" then
		return ui.t("settings.providers.runtime.args_placeholder_codex")
	elseif id == "pi" then
		return ui.t("settings.providers.runtime.args_placeholder_pi")
	end
	return ui.t("settings.providers.runtime.args_placeholder_claude")
end

local function args_row(id: string, c: Context): Node
	clear_saved_error(id, "args")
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
			search.anchor("binary_path", binary_row(id, c)),
			search.anchor("launch_args", args_row(id, c)),
		},
		search.anchor("env_vars", env_section(id, c)),
		notes(id, c),
	}
end

function M.reload(id: string)
	reload_ticket(id):set(reload_ticket(id):peek() + 1)
end

function M.view(id: string, c: Context): Node
	ui.effect(function()
		local device = device_key(c.shown_device())
		local ticket = reload_ticket(id):get()
		if loaded_device(id):peek() ~= device then
			env_epoch(id):add(1)
			reset(id)
			loaded_device(id):set(device)
			reload_seen(id):set(ticket)
			load(id, c, device)
		elseif reload_seen(id):peek() ~= ticket then
			reload_seen(id):set(ticket)
			load(id, c, device, true)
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
