-- Settings → Providers → an agent's Runtime tab: how Zeron starts it on the chosen device

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local toast = require("@ds/toast")
local agent_env = require("@app/screens/settings/agent_env")
local agent_fields = require("@app/screens/settings/agent_fields")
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

local function option_text(id: string, key: string): State<string>
	return ui.state(`settings_agent_runtime_option_{key}_{id}`, "")
end

local function option_saved(id: string, key: string): State<string>
	return ui.state(`settings_agent_runtime_option_saved_{key}_{id}`, "")
end

local function option_error(id: string, key: string): State<string>
	return ui.state(`settings_agent_runtime_option_error_{key}_{id}`, "")
end

local FIELD_STATES = {
	binary = { binary, binary_saved, binary_error },
	args = { args, args_saved, args_error },
}

local function option_value_text(value: any): string
	if type(value) == "boolean" then
		return tostring(value)
	end
	return if type(value) == "string" then value else ""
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

local function field_text(v: any, name: string): string
	if FIELD_STATES[name] then
		return if type(v) == "table" and type(v[name]) == "string" then v[name] else ""
	end
	local o = option_of(v, name)
	return if o then option_value_text(o.value) else ""
end

local field_states: { [string]: any } = {}
local load_generations: { [string]: number } = {}
local env_save_queues: { [string]: any } = {}

local function field_state(id: string, device: string, name: string): any
	local key = `{id}|{device}|{name}`
	local state = field_states[key]
	if not state then
		state = { ticket = 0, in_flight = 0, saved = 0, wanted = nil, params = nil }
		field_states[key] = state
	end
	return state
end

local function env_save_queue(id: string, device: string): any
	local key = `{id}|{device}`
	local queue = env_save_queues[key]
	if not queue then
		queue = { waiting = {}, running = false, saved = 0 }
		env_save_queues[key] = queue
	end
	return queue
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
	for _, key in agent_fields.OPTIONS do
		option_text(id, key):set("")
		option_saved(id, key):set("")
		option_error(id, key):set("")
	end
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
		newer_file = true,
		not_a_number = true,
		out_of_range = true,
		not_a_choice = true,
		unsupported = true,
		not_added = true,
		not_absolute_dir = true,
		dir_not_found = true,
		not_a_dir = true,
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

local function states_for(id: string, name: string): (State<string>, State<string>, State<string>)
	local states = FIELD_STATES[name]
	if not states then
		return option_text(id, name), option_saved(id, name), option_error(id, name)
	end
	return states[1](id), states[2](id), states[3](id)
end

local function restore_wanted(id: string, device: string, name: string)
	local state = field_state(id, device, name)
	if state.in_flight == 0 or type(state.wanted) ~= "string" then
		return
	end
	local value, saved, _problem = states_for(id, name)
	if value:peek() == saved:peek() then
		value:set(state.wanted)
	end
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

local function args_problem_text(id: string): string
	local v = launch(id):get()
	local problem = if type(v) == "table" then v.argsProblem else nil
	if type(problem) == "table" then
		return error_text(problem)
	end
	return ""
end

local function merge_launch(id: string, name: string, next: any)
	local current = launch(id):peek()
	local merged = if type(current) == "table" then table.clone(current) else {}
	merged.file = next.file
	if name == "binary" then
		merged.supported = next.supported
		merged.fields = next.fields
		merged.binary = next.binary
		merged.resolved = next.resolved
		merged.problem = next.problem
	elseif name == "args" then
		merged.args = next.args
		merged.argsProblem = next.argsProblem
	else
		merged.options = next.options
	end
	launch(id):set(merged)
end

local function merge_env(id: string, next: any)
	local current = launch(id):peek()
	local merged = if type(current) == "table" then table.clone(current) else {}
	merged.env = next.env
	merged.file = next.file
	launch(id):set(merged)
end

local function apply_view(id: string, name: string, v: any, sent: string)
	local value, saved, problem = states_for(id, name)
	local next = if type(v) == "table" and type(v.view) == "table" then v.view else v
	merge_launch(id, name, next)
	local text = field_text(next, name)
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
	local field = agent_fields.named(name)
	return if field then ui.t(field.label):get() else name
end

local function send_field(id: string, c: Context, name: string, device: string, text: string, params: { [string]: any })
	local _value, _saved, problem = states_for(id, name)
	local state = field_state(id, device, name)
	state.ticket += 1
	state.in_flight += 1
	local function finished()
		state.in_flight = math.max(0, state.in_flight - 1)
	end
	local function send_wanted()
		local next_text = state.wanted
		local next_params = state.params
		if type(next_text) == "string" and next_text ~= text and type(next_params) == "table" then
			send_field(id, c, name, device, next_text, next_params)
		end
	end
	host.call("settings.engine", { method = "SetAgentLaunch", params = params }):after(function(v: any)
		finished()
		local same_device = on_device(id, c, device)
		if type(v) ~= "table" or v.ok ~= false then
			state.saved += 1
		end
		if type(v) == "table" and v.ok == false then
			local message = error_text(error_for(v.errors, name), option_of(launch(id):peek(), name))
			if same_device and state.wanted == text then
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
	local state = field_state(id, device, name)
	local flying = state.in_flight > 0
	if text == (if flying then state.wanted else saved:peek()) then
		return
	end
	local patch: { [string]: any } = {}
	if FIELD_STATES[name] then
		patch[name] = text
	else
		local o = option_of(launch(id):peek(), name)
		local value: any = text
		if o and o.kind == "switch" and text ~= "" then
			value = text == "true"
		end
		patch.options = { [name] = value }
	end
	local params = c.engine_params({ harness = id, patch = patch })
	state.wanted = text
	state.params = params
	if flying then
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
		use_sign_in = true,
		use_config_dir = true,
		duplicate = true,
		changed = true,
		bad_value = true,
		value_needed = true,
		too_many = true,
		secret_not_stored = true,
		secret_store_locked = true,
		stored_not_saved = true,
	}
	if code == "newer_file" or code == "not_added" then
		return error_text(e)
	end
	if not known[code] then
		return ui.t("settings.engine.couldnt_save"):get()
	end
	return ui.t(`settings.providers.env_vars.errors.{code}`, { name = name }):get()
end

local function answer_env_save(item: any, reply: any, rejected: boolean)
	item.done = true
	item.reply = reply
	item.rejected = rejected
	if rejected then
		if item.fail then
			item.fail(reply)
		end
	elseif item.ok then
		item.ok(reply)
	end
end

local function send_next_env_save(id: string, c: Context, device: string)
	local queue = env_save_queue(id, device)
	if queue.running then
		return
	end
	local item = table.remove(queue.waiting, 1)
	if not item then
		return
	end
	queue.running = true
	host.call("settings.engine", { method = "SetAgentLaunch", params = item.params }):after(function(v: any)
		queue.running = false
		if type(v) == "table" and v.ok == false then
			local problem = error_for(v.errors, "env")
			if type(problem) == "table" and problem.code == "changed" and fresh(id, c, device) then
				M.reload(id)
			end
			answer_env_save(item, { text = env_error_text(problem), code = if type(problem) == "table" then problem.code else nil }, false)
		elseif type(v) == "table" and v.ok == true and type(v.view) == "table" then
			queue.saved += 1
			if on_device(id, c, device) then
				merge_env(id, v.view)
			end
			answer_env_save(item, nil, false)
		else
			answer_env_save(item, { message = "bad_reply" }, true)
		end
		send_next_env_save(id, c, device)
	end, function(err: any)
		queue.running = false
		if fresh(id, c, device) and failure_word(err) == "outdated" then
			status(id):set("outdated")
		end
		answer_env_save(item, err, true)
		send_next_env_save(id, c, device)
	end)
end

local function save_env(id: string, c: Context, patch: agent_env.Patch): any
	local device = device_key(c.shown_device())
	field_state(id, device, "env").ticket += 1
	local params = c.engine_params({ harness = id, patch = { env = patch } })
	local item = { params = params, done = false, rejected = false, reply = nil, ok = nil, fail = nil }
	local p = {}
	function p.after(_self: any, ok: ((any) -> ())?, fail: ((any) -> ())?)
		item.ok = ok
		item.fail = fail
		if item.done then
			if item.rejected then
				if fail then
					fail(item.reply)
				end
			elseif ok then
				ok(item.reply)
			end
		end
	end
	table.insert(env_save_queue(id, device).waiting, item)
	send_next_env_save(id, c, device)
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

local function merge_quiet_launch(id: string, next: any, binary_backed: boolean, args_backed: boolean, options_backed: boolean)
	local current = launch(id):peek()
	local merged = if type(current) == "table" then table.clone(current) else {}
	merged.supported = next.supported
	merged.fields = next.fields
	merged.env = next.env
	merged.file = next.file
	if binary_backed then
		merged.binary = next.binary
		merged.resolved = next.resolved
		merged.problem = next.problem
	end
	if args_backed then
		merged.args = next.args
		merged.argsProblem = next.argsProblem
	end
	if options_backed then
		merged.options = next.options
	end
	launch(id):set(merged)
end

local function quiet_field(id: string, device: string, name: string, text: string, sent: any): boolean
	local value, saved, problem = states_for(id, name)
	local state = field_state(id, device, name)
	if state.ticket ~= sent.ticket or state.in_flight > 0 or sent.flying then
		local untouched = value:peek() == saved:peek()
		local backed = state.saved == sent.saved
		if backed then
			saved:set(text)
		end
		if untouched and state.in_flight == 0 then
			value:set(saved:peek())
		end
		return backed
	end
	if value:peek() == saved:peek() then
		value:set(text)
		problem:set("")
	end
	saved:set(text)
	if name == "binary" then
		binary_warning(id):set(false)
	end
	return true
end

local function load(id: string, c: Context, device: string, quiet: boolean?)
	if not quiet then
		status(id):set("loading")
	end
	load_generations[id] = (load_generations[id] or 0) + 1
	local generation = load_generations[id]
	local function sent_of(name: string): any
		local state = field_state(id, device, name)
		return { ticket = state.ticket, saved = state.saved, flying = state.in_flight > 0 }
	end
	local binary_sent, args_sent = sent_of("binary"), sent_of("args")
	local options_sent = {}
	for _, key in agent_fields.OPTIONS do
		options_sent[key] = sent_of(key)
	end
	local env_saved = env_save_queue(id, device).saved
	host.call("settings.engine", { method = "GetAgentLaunch", params = c.engine_params({ harness = id }) }):after(function(v: any)
		if load_generations[id] ~= generation or not fresh(id, c, device) then
			return
		end
		if type(v) ~= "table" or v.supported == false then
			status(id):set("failed")
			return
		end
		local env_changed = env_save_queue(id, device).saved ~= env_saved
		local options_saved = true
		for key, sent in options_sent do
			options_saved = options_saved and field_state(id, device, key).saved == sent.saved
		end
		local file_backed = field_state(id, device, "binary").saved == binary_sent.saved
			and field_state(id, device, "args").saved == args_sent.saved
			and options_saved
			and not env_changed
		if env_changed or not file_backed then
			v = table.clone(v)
			if env_changed then
				v.env = env_vars(id)
			end
			if not file_backed then
				v.file = nil
			end
		end
		local binary_text = if type(v.binary) == "string" then v.binary else ""
		local args_text = if type(v.args) == "string" then v.args else ""
		local binary_backed = quiet_field(id, device, "binary", binary_text, binary_sent)
		local args_backed = quiet_field(id, device, "args", args_text, args_sent)
		local options_backed = true
		for key, sent in options_sent do
			options_backed = quiet_field(id, device, key, field_text(v, key), sent) and options_backed
		end
		if quiet then
			merge_quiet_launch(id, v, binary_backed, args_backed, options_backed)
		else
			launch(id):set(v)
		end
		if binary_backed or not quiet then
			set_launch_problem(id, v, binary_text)
		end
		status(id):set("ready")
	end, function(err: any)
		if load_generations[id] ~= generation or not fresh(id, c, device) then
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

local function registry_agent(id: string): boolean
	return string.sub(id, 1, 4) == "acp."
end

local function own_agent(id: string): boolean
	return string.sub(id, 1, 8) == "acp.own."
end

local function binary_description(id: string): any
	if own_agent(id) then
		return ui.t("settings.providers.runtime.binary_own")
	elseif registry_agent(id) then
		return ui.t("settings.providers.runtime.binary_registry")
	end
	return nil
end

local function binary_row(id: string, c: Context, f: agent_fields.Field): Node
	clear_saved_error(id, "binary")
	ui.effect(function()
		local text = binary(id):get()
		local message = binary_problem(id):get()
		if message ~= "" and text ~= binary_problem_for(id):get() then
			binary_problem(id):set("")
		end
	end)
	return ds.Settings.Row {
		label = ui.t(f.label),
		description = binary_description(id),
		stacked = true,
		control = ui.column {
			w_full = true,
			gap = "$zeron.space.tight",
			ds.TextField {
				value = binary(id),
				name = ui.t(f.label),
				placeholder = if f.placeholder then ui.t(f.placeholder) else nil,
				mono = true,
				clearable = true,
				w_full = true,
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
				on_clear = function()
					save(id, c, "binary", "")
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
	elseif id == "devin" then
		return ui.t("settings.providers.runtime.args_placeholder_devin")
	elseif id == "opencode" then
		return ui.t("settings.providers.runtime.args_placeholder_opencode")
	elseif id ~= "claude-code" then
		return ui.t("settings.providers.runtime.args_placeholder_other")
	end
	return ui.t("settings.providers.runtime.args_placeholder_claude")
end

local ARGS_AFTER_ZERON = { fx = true, hermes = true, devin = true, grok = true, muse = true, opencode = true }

local function args_description(id: string): any
	if own_agent(id) then
		return ui.t("settings.providers.runtime.args_own")
	end
	return if ARGS_AFTER_ZERON[id] then ui.t("settings.providers.runtime.args_after") else nil
end

local function args_row(id: string, c: Context, f: agent_fields.Field): Node
	clear_saved_error(id, "args")
	return ds.Settings.Row {
		label = ui.t(f.label),
		description = args_description(id),
		stacked = true,
		control = ui.column {
			w_full = true,
			gap = "$zeron.space.tight",
			ds.TextArea {
				value = args(id),
				name = ui.t(f.label),
				placeholder = args_placeholder(id),
				mono = true,
				rows = 1,
				max_rows = 4,
				w_full = true,
				error = function(): string?
					local e = args_error(id):get()
					if e ~= "" then
						return e
					end
					local problem = args_problem_text(id)
					return if problem == "" then nil else problem
				end,
				on_blur = function()
					save_changed(id, c, "args")
				end,
			},
		},
	}
end

local function option_problem_text(id: string, key: string): string
	local o = option_of(launch(id):get(), key)
	if o and type(o.problem) == "string" and (o.problem ~= "not_offered" or type(o.choices) == "table") then
		return error_text({ code = o.problem }, o)
	end
	return ""
end

local function option_control(id: string, c: Context, f: agent_fields.Field, o: any): Node
	local value, _saved, problem = states_for(id, f.name)
	local function error(): string?
		local e = problem:get()
		if e ~= "" then
			return e
		end
		local stored = option_problem_text(id, f.name)
		return if stored == "" then nil else stored
	end
	if o.kind == "select" then
		return ds.Select {
			value = value,
			name = ui.t(f.label),
			options = function(): { any }
				local now = option_of(launch(id):get(), f.name) or o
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
			on_change = function(choice: any)
				save(id, c, f.name, if type(choice) == "string" then choice else "")
			end,
		}
	elseif o.kind == "switch" then
		local on = ui.state(`settings_agent_runtime_option_on_{f.name}_{id}`, false)
		ui.effect(function()
			on:set(value:get() == "true")
		end)
		return ds.Switch {
			value = on,
			label = ui.t(f.label),
			on_change = function(next: boolean)
				value:set(tostring(next))
				save(id, c, f.name, tostring(next))
			end,
		}
	end
	return ds.TextField {
		value = value,
		name = ui.t(f.label),
		placeholder = if f.placeholder then ui.t(f.placeholder) else nil,
		clearable = true,
		w_full = true,
		error = error,
		on_commit = function(text: string)
			save(id, c, f.name, text)
		end,
		on_clear = function()
			save(id, c, f.name, "")
		end,
		on_blur = function()
			save_changed(id, c, f.name)
		end,
	}
end

local function option_row(id: string, c: Context, f: agent_fields.Field): Node
	clear_saved_error(id, f.name)
	local o = option_of(launch(id):peek(), f.name) or { kind = "text" }
	return ds.Settings.Row {
		label = ui.t(f.label),
		description = if f.description then ui.t(f.description) else nil,
		stacked = o.kind == "text",
		control = option_control(id, c, f, o),
	}
end

local function notes(id: string, c: Context, has_env: boolean): Node
	return ui.column {
		w_full = true,
		px = ds.Settings.inset(),
		gap = "$space.1",
		quiet(ui.t("settings.providers.runtime.applies")),
		ui.show(function(): boolean
			return has_env
		end, function(): Node
			return quiet(ui.t("settings.providers.runtime.precedence"))
		end),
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

local function file_notice(id: string): string
	local v = launch(id):get()
	local file = if type(v) == "table" then v.file else nil
	if file == "newer" or file == "unreadable" or file == "reset" then
		return ui.t(`settings.providers.runtime.file_{file}`):get()
	end
	return ""
end

local function fields_of(id: string): { string }
	return agent_fields.of_view(launch(id):peek()) or {}
end

local function ready(id: string, c: Context): Node
	local shown = fields_of(id)
	local rows = {}
	local env: Node? = nil
	for _, f in agent_fields.LIST do
		if not table.find(shown, f.name) then
			continue
		end
		if f.kind == "path" then
			table.insert(rows, search.anchor(f.key, binary_row(id, c, f)))
		elseif f.kind == "args" then
			table.insert(rows, search.anchor(f.key, args_row(id, c, f)))
		elseif f.kind == "env" then
			env = search.anchor(f.key, env_section(id, c))
		elseif f.kind == "option" then
			table.insert(rows, search.anchor(f.key, option_row(id, c, f)))
		end
	end
	local body: { any } = {
		w_full = true,
		gap = "$space.3",
		ui.show(function(): boolean
			return file_notice(id) ~= ""
		end, function(): Node
			return ui.div {
				px = ds.Settings.inset(),
				ds.Hint {
					function(): string
						return file_notice(id)
					end,
				},
			}
		end),
	}
	if #rows > 0 then
		table.insert(body, ds.Settings.Group(rows))
	end
	if env then
		table.insert(body, env)
	end
	table.insert(body, notes(id, c, env ~= nil))
	return ui.column(body)
end

function M.reload(id: string)
	reload_ticket(id):set(reload_ticket(id):peek() + 1)
end

local function watch(id: string, c: Context)
	ui.effect(function()
		if c.on_cloud and c.on_cloud() then
			return
		end
		local device = device_key(c.shown_device())
		local ticket = reload_ticket(id):get()
		if loaded_device(id):peek() ~= device then
			env_epoch(id):add(1)
			reset(id)
			restore_wanted(id, device, "binary")
			restore_wanted(id, device, "args")
			for _, key in agent_fields.OPTIONS do
				restore_wanted(id, device, key)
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
		return ds.ProviderCard.Loading()
	end
	return ui.presence(function(): string
		return status(id):get()
	end, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
end

return M
