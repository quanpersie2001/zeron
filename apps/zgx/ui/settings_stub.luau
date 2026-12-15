local host = require("@app/screens/settings/host")
local api = require("@account/api")
local auth = require("@account/auth")

local M = {}

local calls = ui.state("settings_stub_calls", {} :: { string })
local voice = ui.state("settings_stub_voice", { cohere = "absent", supported = true } :: any)
local refuse = ui.state("settings_stub_refuse", false)
local role = ui.state("settings_stub_role", "admin")
local about_next = ui.state("settings_stub_about_next", "ok")
local delete_word = ui.state("settings_stub_delete_word", "ok")
local step_up_word = ui.state("settings_stub_step_up_word", "ok")
local keys_mode = ui.state("settings_stub_keys", "some")
local signing_keys = {
	{ key = "k_dev", fingerprint = "9f3a 21c0 77be 04d1 aa10 bb20 cc30 dd40", device_name = "dev", device_id = "d_dev", this_device = false, created_at = 1793600000 },
	{ key = "k_old", fingerprint = "0b0b 1c1c 2d2d 3e3e 4f4f 5a5a 6b6b 7c7c", device_name = "old-laptop", device_id = "d_old", this_device = false, created_at = 1780000000, revoked_at = 1785000000 },
	{ key = "k_mac", fingerprint = "a1b2 c3d4 e5f6 0718 2930 4a5b 6c7d 8e9f", device_name = "Ada's MacBook Pro", device_id = "d_mac", this_device = true, created_at = 1790000000 },
}
local signing_in: { ok: any, bad: any }? = nil
local function waiting(): any
	local p = {}
	function p.after(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
		signing_in = { ok = ok, bad = bad }
	end
	return p
end
local function signed_in_again(word: string?)
	local w = signing_in
	signing_in = nil
	if not w then
		return
	end
	if word then
		if w.bad then
			w.bad({ message = word })
		end
	elseif w.ok then
		w.ok(true)
	end
end
local photo_word = ui.state("settings_stub_photo_word", "ok")
local launch_mode = ui.state("settings_stub_launch_mode", "ok")
local launch_file = ui.state("settings_stub_launch_file", nil :: string?)
local launch_get_wait = ui.state("settings_stub_launch_get_wait", false)
local launch_not_added = ui.state("settings_stub_launch_not_added", false)
local launch_save_wait = ui.state("settings_stub_launch_save_wait", false)
local pending_launch_get: any = nil
local pending_launch_saves: { any } = {}
local model_lists = ui.state("settings_stub_models", {} :: { [string]: any })
local models_mode = ui.state("settings_stub_models_mode", "ok")
local models_wait = ui.state("settings_stub_models_wait", false)
local pending_models: any = nil
local last_crop = ui.state("settings_stub_last_crop", {} :: any)
local box_gemini = ui.state("settings_stub_box_gemini", false)
local agents_both = ui.state("settings_stub_agents_both", false)
local photo_n = 0

local function log(entry: string)
	calls:push(entry)
end

local function settled(value: any, word: string?): any
	local p = { done = true, value = if word then nil else value, error = if word then { message = word } else nil }
	function p.after(self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
		if word then
			if bad then
				bad({ message = word })
			end
		elseif ok then
			ok(value)
		end
	end
	return p
end

local function change(value: any): any
	if refuse:peek() then
		refuse:set(false)
		return settled(nil, "refused")
	end
	return settled(value)
end

local me = { first_name = "Ada", last_name = "Lovelace", name = "Ada Lovelace", email = "ada@example.net" }
local card: api.Card = {
	username = "ada",
	first_name = "Ada",
	number = 1815,
	joined_on = "2026-10-31",
	badges = {},
	scene = 0,
	holo = "glyph",
	sky = 0,
}
local members = {
	{ id = "om_ada", name = "Ada Lovelace", email = "ada@example.net", role = "admin", you = true, username = "ada" },
	{ id = "om_grace", name = "Grace Hopper", email = "grace@example.net", role = "member" },
	{ id = "om_alan", name = "Alan Turing", email = "alan@example.net", role = "member" },
}
local invitations = {
	{ id = "inv_1", email = "edsger@example.net", state = "pending", created_at = "2026-10-30T10:00:00Z" },
	{ id = "inv_2", email = "barbara@example.net", state = "expired", created_at = "2026-10-01T10:00:00Z" },
}
local engine: { [string]: any } = {
	GetCommitCredit = { enabled = false, cloud = false },
	GetWorktreeSettings = {
		settings = { useCustomDirectory = false },
		defaultDirectory = "~/.zeron/worktrees",
		effectiveDirectory = "~/.zeron/worktrees",
	},
	GetTitleSettings = {},
	GetNativeSubagents = { switchable = { "claude-code" }, off = {} },
	GetCodeMode = { supported = { "codex", "muse" }, enabled = {} },
	GetZeronMcpOnly = { supported = { "claude-code", "codex", "pi" }, on = {} },
	GetBackgroundSettings = { keepRunningAfterQuit = true },
}
local banners = { desktop = true, background_only = true, agent_updates = true }
local error_reporting = { enabled = true, envDisabled = false }

local launch_old = ui.state("settings_stub_launch_old", false)

local function copy_launch(v: any): any
	local out = table.clone(v)
	if launch_old:peek() then
		out.fields = nil
		out.options = nil
	elseif type(v.options) == "table" then
		out.options = {}
		for i, o in v.options do
			out.options[i] = table.clone(o)
		end
	end
	if type(v.resolved) == "table" then
		out.resolved = table.clone(v.resolved)
	end
	if type(v.env) == "table" then
		out.env = {}
		for i, row in v.env do
			out.env[i] = if row.secret then { name = row.name, secret = true, problem = row.problem } else table.clone(row)
		end
	end
	return out
end

local ALL_FIELDS = { "binary", "args", "env" }
local CLAUDE_FIELDS = { "binary", "args", "env", "config_dir", "auto_compact_window" }
local CODEX_FIELDS = { "binary", "args", "env", "config_dir" }
local LAUNCH_FIELDS: { [string]: { string } } = {
	["claude-code"] = CLAUDE_FIELDS,
	codex = CODEX_FIELDS,
	pi = ALL_FIELDS,
	opencode = ALL_FIELDS,
	fx = ALL_FIELDS,
	hermes = ALL_FIELDS,
	devin = ALL_FIELDS,
	grok = ALL_FIELDS,
	muse = ALL_FIELDS,
}

local function launch_fields(harness: string): { string }
	if LAUNCH_FIELDS[harness] then
		return LAUNCH_FIELDS[harness]
	elseif string.sub(harness, 1, 8) == "acp.own." then
		return { "binary", "args", "env", "sign_in_method" }
	elseif string.sub(harness, 1, 4) == "acp." then
		return { "binary", "env", "sign_in_method" }
	end
	return {}
end

local function automatic_launch(harness: string): any
	local program = if harness == "claude-code" then "claude" else harness
	local fields = launch_fields(harness)
	return {
		supported = #fields > 0,
		fields = fields,
		binary = "",
		args = "",
		env = {},
		options = if table.find(fields, "config_dir")
			then { { key = "config_dir", kind = "text", value = nil } }
			elseif table.find(fields, "sign_in_method") then {
				{
					key = "sign_in_method",
					kind = "select",
					choices = {
						{ value = "oauth-personal", label = "Log in with Google" },
						{ value = "vertex-ai", label = "Vertex AI" },
					},
					value = nil,
				},
			}
			else nil,
		resolved = { path = `/usr/local/bin/{program}`, version = "2.1.0", source = "found" },
	}
end

local launch_views: { [string]: any } = {
	["|claude-code"] = {
		supported = true,
		fields = CLAUDE_FIELDS,
		options = {
			{ key = "config_dir", kind = "text", value = nil },
			{ key = "auto_compact_window", kind = "text", min = 100000, max = 1000000, value = nil },
		},
		binary = "",
		args = "",
		env = {
			{ name = "PLAIN", secret = false, value = "plain-old" },
			{ name = "TOKEN", secret = true, value = "token-value" },
		},
		resolved = { path = "/usr/local/bin/claude", version = "2.1.0", source = "found" },
	},
	["|codex"] = automatic_launch("codex"),
	["box|codex"] = {
		supported = true,
		fields = ALL_FIELDS,
		binary = "/opt/codex/bin/codex",
		args = "--remote",
		env = {
			{ name = "BOX_VAR", secret = false, value = "box-value" },
		},
		resolved = { path = "/opt/codex/bin/codex", version = "9.0.0", source = "custom" },
	},
	["|pi"] = {
		supported = true,
		fields = ALL_FIELDS,
		binary = "",
		args = "--no-skills",
		env = {
			{ name = "PI_TOKEN", secret = true, value = "pi-token-value" },
		},
		resolved = { path = "/usr/local/bin/pi", version = "0.4.0", source = "environment" },
	},
}

local function launch_key(params: any): string
	return `{params.targetDeviceId or ""}|{params.harness or ""}`
end

local function launch_view(params: any): any
	local key = launch_key(params)
	if not launch_views[key] then
		launch_views[key] = automatic_launch(params.harness or "pi")
	end
	return launch_views[key]
end

local function encode_env_patch(patch: any): string
	local out: { string } = {}
	for _, p in patch.put or {} do
		local value = if p.value == nil then "keep" else "set"
		table.insert(out, `put:{p.was or ""}>{p.name}:{value}:{tostring(p.secret)}`)
	end
	for _, name in patch.remove or {} do
		table.insert(out, `remove:{name}`)
	end
	return table.concat(out, "|")
end

local function log_launch(method: string, params: any)
	local target = params.targetDeviceId or "here"
	if method == "GetAgentLaunch" then
		log(`settings.engine:GetAgentLaunch:{params.harness}:{target}`)
		return
	end
	local patch = params.patch or {}
	if patch.env ~= nil then
		log(`settings.engine:SetAgentLaunch:{params.harness}:env:{encode_env_patch(patch.env)}:{target}`)
		return
	end
	if patch.options ~= nil then
		for key, value in patch.options do
			log(`settings.engine:SetAgentLaunch:{params.harness}:option:{key}={tostring(value)}:{target}`)
		end
		return
	end
	local name = if patch.binary ~= nil then "binary" else "args"
	log(`settings.engine:SetAgentLaunch:{params.harness}:{name}:{patch[name] or ""}:{target}`)
end

local function binary_problem(text: string): (string?, string?)
	if text == "" then
		return nil, nil
	elseif string.find(text, "not_absolute", 1, true) then
		return "not_absolute", nil
	elseif string.find(text, "missing", 1, true) then
		return "not_found", nil
	elseif string.find(text, "noexec", 1, true) then
		return "not_executable", nil
	elseif string.find(text, "too_long", 1, true) then
		return "too_long", nil
	elseif string.find(text, "couldnt", 1, true) then
		return "couldnt_save", nil
	end
	return nil, nil
end

local function args_problem(text: string): (string?, string?)
	if text == "unclosed_quote" then
		return "unclosed_quote", nil
	elseif text == "shell_syntax" then
		return "shell_syntax", nil
	elseif text == "too_long" then
		return "too_long", nil
	elseif string.find(text, "couldnt", 1, true) then
		return "couldnt_save", nil
	elseif text == "not_a_flag" then
		return "not_a_flag", text
	elseif text == "--reserved" then
		return "reserved_flag", text
	end
	return nil, nil
end

local function env_name_code(harness: string, name: string): string?
	if (harness == "claude-code" and name == "CLAUDE_CONFIG_DIR") or (harness == "codex" and name == "CODEX_HOME") then
		return "use_config_dir"
	elseif name == "BAD_NAME" then
		return "bad_name"
	elseif name == "RESERVED_NAME" then
		return "reserved_name"
	elseif name == "SIGN_IN_NAME" then
		return "use_accounts"
	elseif name == "SIGNED_IN_NAME" then
		return "use_sign_in"
	end
	return nil
end

local function env_error(name: string?, code: string): any
	return { field = "env", name = name, code = code }
end

local function find_env(env: { any }, name: string): number?
	for i, row in env do
		if row.name == name then
			return i
		end
	end
	return nil
end

local function apply_env_patch(current: any, harness: string, patch: any): ({ any }?, any?)
	local env = {}
	for _, row in current or {} do
		table.insert(env, table.clone(row))
	end
	for _, name in patch.remove or {} do
		local at = find_env(env, name)
		if at then
			table.remove(env, at)
		end
	end
	for _, put in patch.put or {} do
		local code = env_name_code(harness, put.name)
		if code then
			return nil, env_error(put.name, code)
		end
		if put.name == "TOO_MANY" then
			return nil, env_error(put.name, "too_many")
		end
		if put.value ~= nil and string.find(put.value, "couldnt", 1, true) then
			return nil, env_error(put.name, "couldnt_save")
		end
		if put.value == "bad_value" then
			return nil, env_error(put.name, "bad_value")
		end
		if put.value == "not_stored" then
			return nil, env_error(put.name, "secret_not_stored")
		end
		if put.value == "locked" then
			return nil, env_error(put.name, "secret_store_locked")
		end
		local at: number? = nil
		if put.was ~= nil then
			at = find_env(env, put.was)
			if not at then
				return nil, env_error(put.name, "changed")
			end
			if put.was ~= put.name and find_env(env, put.name) then
				return nil, env_error(put.name, "duplicate")
			end
		elseif put.add then
			if find_env(env, put.name) then
				return nil, env_error(put.name, "duplicate")
			end
		else
			at = find_env(env, put.name)
		end
		if at then
			local row = table.clone(env[at])
			if put.value ~= nil then
				row.value = put.value
			elseif row.secret and not put.secret then
				return nil, env_error(put.name, "value_needed")
			end
			row.name = put.name
			row.secret = put.secret
			row.problem = nil
			env[at] = row
		else
			if put.value == nil then
				return nil, env_error(put.name, "value_needed")
			end
			table.insert(env, { name = put.name, value = put.value, secret = put.secret })
		end
	end
	local seen: { [string]: boolean } = {}
	for _, row in env do
		if seen[row.name] then
			return nil, env_error(row.name, "duplicate")
		end
		seen[row.name] = true
	end
	return env, nil
end

local function save_env_launch(params: any, view: any, patch: any): any
	local next_env, problem = apply_env_patch(view.env, params.harness or "", patch)
	if problem then
		return settled({ ok = false, errors = { problem } })
	end
	view.env = next_env
	launch_file:set(nil)
	return settled({ ok = true, view = copy_launch(view), warnings = {} })
end

local function answer_launch_now(params: any): any
	local mode = launch_mode:peek()
	if mode ~= "ok" then
		if mode == "fail_once" then
			launch_mode:set("ok")
		end
		return settled(nil, if mode == "outdated" then "outdated" else "offline")
	end
	local view = copy_launch(launch_view(params))
	view.file = launch_file:peek()
	return settled(view)
end

local function answer_launch(params: any): any
	if launch_get_wait:peek() then
		launch_get_wait:set(false)
		local answer = answer_launch_now(params)
		local p = { done = false }
		function p.after(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
			pending_launch_get = { answer = answer, ok = ok, bad = bad }
		end
		return p
	end
	local mode = launch_mode:peek()
	if mode ~= "ok" then
		if mode == "fail_once" then
			launch_mode:set("ok")
		end
		local word = if mode == "outdated" then "outdated" else "offline"
		return {
			after = function(_self: any, _ok: ((any) -> ())?, bad: ((any) -> ())?)
				ui.after(0, function()
					if bad then
						bad({ message = word })
					end
				end)
			end,
		}
	end
	local view = copy_launch(launch_view(params))
	view.file = launch_file:peek()
	return {
		after = function(_self: any, ok: ((any) -> ())?, _bad: ((any) -> ())?)
			ui.after(0, function()
				if ok then
					ok(view)
				end
			end)
		end,
	}
end

local function save_option_launch(view: any, options: any): any
	for key, value in options do
		local option = nil
		for _, o in view.options or {} do
			if o.key == key then
				option = o
			end
		end
		if not option then
			return settled({ ok = false, errors = { { field = key, code = "unsupported" } } })
		end
		local text = if type(value) == "string" then string.match(value, "^%s*(.-)%s*$") else value
		if text == "" then
			option.value = nil
		elseif option.kind == "text" and option.min == nil then
			if string.sub(text, 1, 1) ~= "/" then
				return settled({ ok = false, errors = { { field = key, code = "not_absolute_dir" } } })
			elseif string.find(text, "missing", 1, true) then
				return settled({ ok = false, errors = { { field = key, code = "dir_not_found" } } })
			end
			option.value = text
		elseif option.kind == "text" then
			local n = if string.match(text, "^%d+$") then tonumber(text) else nil
			if not n then
				return settled({ ok = false, errors = { { field = key, code = "not_a_number" } } })
			elseif n < option.min or n > option.max then
				return settled({ ok = false, errors = { { field = key, code = "out_of_range" } } })
			end
			option.value = tostring(n)
		else
			option.value = text
		end
		option.problem = nil
	end
	launch_file:set(nil)
	return settled({ ok = true, view = copy_launch(view), warnings = {} })
end

local function save_launch_now(params: any): any
	local mode = launch_mode:peek()
	if mode ~= "ok" then
		if mode == "fail_once" then
			launch_mode:set("ok")
		end
		return settled(nil, if mode == "outdated" then "outdated" else "offline")
	end
	local refused = change(nil)
	if refused.error then
		return refused
	end
	if launch_not_added:peek() then
		return settled({ ok = false, errors = { { field = "agent", code = "not_added" } } })
	end
	local view = launch_view(params)
	local patch = params.patch or {}
	if patch.env ~= nil then
		return save_env_launch(params, view, patch.env)
	end
	if patch.options ~= nil then
		return save_option_launch(view, patch.options)
	end
	local name = if patch.binary ~= nil then "binary" else "args"
	local text = patch[name] or ""
	local code: string?, detail: string? = nil, nil
	if name == "binary" then
		code, detail = binary_problem(text)
	else
		code, detail = args_problem(text)
	end
	if code then
		return settled({ ok = false, errors = { { field = name, code = code, detail = detail } } })
	end
	view[name] = text
	local warnings = {}
	if name == "binary" then
		view.problem = nil
		if text == "" then
			view.resolved = automatic_launch(params.harness or "pi").resolved
		else
			view.resolved = { path = text, version = if string.find(text, "noversion", 1, true) then nil else "9.9.9", source = "custom" }
		end
		if string.find(text, "noversion", 1, true) then
			table.insert(warnings, { field = "binary", code = "version_unknown" })
		end
	else
		view.argsProblem = nil
	end
	launch_file:set(nil)
	return settled({ ok = true, view = copy_launch(view), warnings = warnings })
end

local function save_launch(params: any): any
	if launch_save_wait:peek() then
		launch_save_wait:set(false)
		local answer = save_launch_now(params)
		local p = { done = false }
		function p.after(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
			table.insert(pending_launch_saves, { answer = answer, ok = ok, bad = bad })
		end
		return p
	end
	return save_launch_now(params)
end

local function answer_pending(pending: any, answer: any)
	if not pending then
		return
	end
	if answer.error then
		if pending.bad then
			pending.bad(answer.error)
		end
	elseif pending.ok then
		pending.ok(answer.value)
	end
end

local function answer_launch_save_at(at: number)
	if #pending_launch_saves == 0 then
		return
	end
	local pending = table.remove(pending_launch_saves, at)
	if pending then
		answer_pending(pending, pending.answer)
	end
end

local function copy_models(list: any): any
	if type(list) == "table" and type(list.models) == "table" then
		local out = table.clone(list)
		local rows = {}
		for _, m in list.models do
			table.insert(rows, table.clone(m))
		end
		out.models = rows
		return out
	end
	local out = {}
	for _, m in list or {} do
		table.insert(out, table.clone(m))
	end
	return out
end

local function answer_models_now(params: any): any
	local mode = models_mode:peek()
	if mode ~= "ok" then
		return settled(nil, mode)
	end
	local key = `{params.targetDeviceId or ""}|{params.harness or ""}`
	return settled(copy_models(model_lists:peek()[key]))
end

local function answer_models(params: any): any
	log(`settings.engine:ListModels:{params.harness or ""}:{params.targetDeviceId or "here"}{if params.force then ":force" else ""}`)
	if models_wait:peek() then
		models_wait:set(false)
		local answer = answer_models_now(params)
		local p = { done = false }
		function p.after(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
			pending_models = { answer = answer, ok = ok, bad = bad }
		end
		return p
	end
	return answer_models_now(params)
end

local agent_models = ui.state("settings_stub_agent_models", {} :: { [string]: any })
local agent_models_mode = ui.state("settings_stub_agent_models_mode", "ok")
local agent_models_file = ui.state("settings_stub_agent_models_file", nil :: string?)
local agent_models_wait = ui.state("settings_stub_agent_models_wait", false)
local pending_agent_models: { any } = {}
local usage_fallbacks = ui.state("settings_stub_usage_fallbacks", {} :: { [string]: any })

local CUSTOM_EFFORTS = {
	{ id = "low", label = "Low" },
	{ id = "medium", label = "Medium" },
	{ id = "high", label = "High" },
	{ id = "xhigh", label = "Extra high" },
	{ id = "max", label = "Max" },
}
local CLAUDE_CUSTOM_OPTIONS = {
	{ id = "fastMode", label = "Fast Mode", optionId = "fastMode" },
	{ id = "thinking", label = "Thinking", optionId = "thinking" },
	{ id = "contextWindow", label = "200K Context Window", optionId = "contextWindow" },
	{ id = "contextWindow1m", label = "1M Context Window", optionId = "contextWindow" },
}
local CODEX_CUSTOM_OPTIONS = {
	{ id = "serviceTier", label = "Service Tier", optionId = "serviceTier" },
}
local ALL_CUSTOM_OPTIONS = { "fastMode", "thinking", "contextWindow", "contextWindow1m", "serviceTier" }

local function clone_rows(list: { any }?): { any }
	local out = {}
	for _, row in list or {} do
		local copy = table.clone(row)
		copy.efforts = table.clone(if type(row.efforts) == "table" then row.efforts else {})
		copy.options = table.clone(if type(row.options) == "table" then row.options else {})
		table.insert(out, copy)
	end
	return out
end

local function clone_presets(list: { any }?): { any }
	local out = {}
	for _, row in list or {} do
		table.insert(out, table.clone(row))
	end
	return out
end

local function custom_options_for(harness: string): { any }
	return if harness == "claude-code"
		then CLAUDE_CUSTOM_OPTIONS
		elseif harness == "codex" then CODEX_CUSTOM_OPTIONS
		else {}
end

local function canonical_presets(names: { string }?, presets: { any }): { string }
	local out: { string } = {}
	local groups: { [string]: boolean } = {}
	for _, preset in presets do
		if table.find(names or {}, preset.id) then
			local group = preset.optionId or preset.id
			if not groups[group] then
				groups[group] = true
				table.insert(out, preset.id)
			end
		end
	end
	return out
end

local function preset_error(id: string, names: { string }, presets: { any }, kind: string): any?
	if #names > 8 then
		return { field = "custom", id = id, code = `too_many_{kind}` }
	end
	local seen: { [string]: boolean } = {}
	local groups: { [string]: boolean } = {}
	for _, name in names do
		local preset = nil
		for _, row in presets do
			if row.id == name then
				preset = row
				break
			end
		end
		if kind == "efforts" then
			if not preset then
				return { field = "custom", id = id, code = "unknown_effort" }
			end
		elseif not table.find(ALL_CUSTOM_OPTIONS, name) then
			return { field = "custom", id = id, code = "unknown_option" }
		elseif not preset then
			return { field = "custom", id = id, code = "unsupported_option" }
		end
		local group = if preset then preset.optionId or preset.id else name
		if seen[name] or (kind == "options" and groups[group]) then
			return { field = "custom", id = id, code = `duplicate_{if kind == "efforts" then "effort" else "option"}` }
		end
		seen[name] = true
		groups[group] = true
	end
	return nil
end

local function models_view(params: any, raw: boolean?): any
	local key = `{params.targetDeviceId or ""}|{params.harness or ""}`
	local v = agent_models:peek()[key]
	local custom_ok = params.harness == "claude-code" or params.harness == "codex"
	local custom = clone_rows(if v and v.custom then v.custom else {})
	if not raw then
		for _, row in custom do
			row.efforts = canonical_presets(row.efforts, CUSTOM_EFFORTS)
			row.options = canonical_presets(row.options, custom_options_for(params.harness or ""))
		end
	end
	return {
		customSupported = custom_ok,
		default = if v then v.default else nil,
		custom = custom,
		order = table.clone(if v and v.order then v.order else {}),
		hidden = table.clone(if v and v.hidden then v.hidden else {}),
		favorites = table.clone(if v and v.favorites then v.favorites else {}),
		customEfforts = if custom_ok then clone_presets(CUSTOM_EFFORTS) else nil,
		customOptions = if custom_ok then clone_presets(custom_options_for(params.harness or "")) else nil,
		file = agent_models_file:peek(),
	}
end

local function answer_agent_models_now(method: string, params: any): any
	local target = params.targetDeviceId or "here"
	local mode = agent_models_mode:peek()
	if mode ~= "ok" then
		log(`settings.engine:{method}:{params.harness or ""}:{target}`)
		return settled(nil, mode)
	end
	if method == "GetAgentModels" then
		log(`settings.engine:GetAgentModels:{params.harness or ""}:{target}`)
		return settled(models_view(params))
	end
	local file_state = agent_models_file:peek()
	if file_state == "newer" or file_state == "unreadable" then
		log(`settings.engine:SetAgentModels:{params.harness or ""}:file:{target}`)
		return settled({
			ok = false,
			errors = { { field = "file", code = if file_state == "newer" then "newer_file" else "couldnt_save" } },
		})
	end
	local patch = params.patch or {}
	local v = models_view(params, true)
	local errors = {}
	local parts: { string } = {}
	if patch.custom then
		if not v.customSupported then
			return settled({ ok = false, errors = { { field = "custom", code = "unsupported" } } })
		end
		for _, id in patch.custom.remove or {} do
			table.insert(parts, `custom-remove={id}`)
			for i, m in v.custom do
				if m.id == id then
					table.remove(v.custom, i)
					break
				end
			end
			local at = table.find(v.order, id)
			if at then
				table.remove(v.order, at)
			end
			local favorite_at = table.find(v.favorites, id)
			if favorite_at then
				table.remove(v.favorites, favorite_at)
			end
			if v.default == id then
				v.default = nil
			end
		end
		for _, put in patch.custom.put or {} do
			table.insert(parts, `custom-put={put.id}`)
			if string.sub(put.id, 1, 1) == "-" then
				table.insert(errors, { field = "custom", id = put.id, code = "dash" })
			else
				local options_presets = custom_options_for(params.harness or "")
				local effort_problem = if put.efforts then preset_error(put.id, put.efforts, CUSTOM_EFFORTS, "efforts") else nil
				local option_problem = if put.options then preset_error(put.id, put.options, options_presets, "options") else nil
				if effort_problem then
					table.insert(errors, effort_problem)
				elseif option_problem then
					table.insert(errors, option_problem)
				else
					local at = nil
					for i, m in v.custom do
						if m.id == put.id then
							at = i
							break
						end
					end
					local row = if at then v.custom[at] else { id = put.id, efforts = {}, options = {} }
					row.label = put.label
					if put.efforts then
						row.efforts = canonical_presets(put.efforts, CUSTOM_EFFORTS)
					end
					if put.options then
						row.options = canonical_presets(put.options, options_presets)
					end
					if not at then
						table.insert(v.custom, row)
					end
				end
			end
		end
	end
	if patch.order then
		table.insert(parts, `order={table.concat(patch.order, ",")}`)
		v.order = table.clone(patch.order)
		if #v.order > 500 then
			table.insert(errors, { field = "order", code = "too_many" })
		end
	end
	if patch.hidden then
		for _, id in patch.hidden.remove or {} do
			table.insert(parts, `hidden-remove={id}`)
			local at = table.find(v.hidden, id)
			if at then
				table.remove(v.hidden, at)
			end
		end
		for _, id in patch.hidden.add or {} do
			table.insert(parts, `hidden-add={id}`)
			local invalid = nil
			if string.find(id, "%S") == nil then
				invalid = "empty"
			elseif #id > 256 then
				invalid = "too_long"
			elseif string.find(id, "%c") ~= nil then
				invalid = "control"
			end
			if invalid then
				table.insert(errors, { field = "hidden", id = id, code = invalid })
			elseif not table.find(v.hidden, id) then
				table.insert(v.hidden, id)
			end
		end
	end
	if patch.hidden and #v.hidden > 500 then
		table.insert(errors, { field = "hidden", code = "too_many" })
	end
	if patch.favorite then
		for _, change in patch.favorite do
			table.insert(parts, `favorite-{if change.favorite then "add" else "remove"}={change.id}`)
			local at = table.find(v.favorites, change.id)
			if change.favorite and not at then
				table.insert(v.favorites, change.id)
			elseif not change.favorite and at then
				table.remove(v.favorites, at)
			end
		end
		if #v.favorites > 500 then
			table.insert(errors, { field = "favorite", code = "too_many" })
		end
	end
	if patch.default ~= nil then
		table.insert(parts, `default={patch.default}`)
		v.default = if patch.default == "" then nil else patch.default
	end
	if v.default and table.find(v.hidden, v.default) then
		table.insert(errors, { field = "default", id = v.default, code = "hidden" })
	end
	log(`settings.engine:SetAgentModels:{params.harness or ""}:{table.concat(parts, "&")}:{target}`)
	if #errors > 0 then
		return settled({ ok = false, errors = errors })
	end
	agent_models:set_key({ `{params.targetDeviceId or ""}|{params.harness or ""}` }, { default = v.default, custom = v.custom, order = v.order, hidden = v.hidden, favorites = v.favorites })
	return settled({ ok = true, view = models_view(params) })
end

local function answer_agent_models(method: string, params: any): any
	local answer = answer_agent_models_now(method, params)
	if not agent_models_wait:peek() then
		return answer
	end
	local p = { done = false }
	function p.after(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
		table.insert(pending_agent_models, { answer = answer, ok = ok, bad = bad })
	end
	return p
end

local function copy_fallback(value: any): any
	if type(value) ~= "table" then
		return nil
	end
	return { harness = value.harness, model = value.model }
end

local function usage_fallback_view(params: any): any
	local key = params.targetDeviceId or ""
	return { usageFallback = copy_fallback(usage_fallbacks:peek()[key]) }
end

local function answer_usage_fallback(method: string, params: any): any
	local key = params.targetDeviceId or ""
	log(`settings.engine:{method}:{key}`)
	if method == "GetUsageFallback" then
		return settled(usage_fallback_view(params))
	end
	local fallback = params.fallback
	if fallback == ui.null then
		fallback = nil
	end
	if fallback ~= nil then
		local good = type(fallback) == "table"
			and type(fallback.harness) == "string"
			and fallback.harness ~= ""
			and not string.find(fallback.harness, "/", 1, true)
			and type(fallback.model) == "string"
			and fallback.model ~= ""
		if not good then
			return settled({ ok = false, errors = { { field = "fallback", code = "empty" } } })
		end
	end
	usage_fallbacks:set_key({ key }, copy_fallback(fallback))
	return settled({ ok = true, view = usage_fallback_view(params) })
end

local function find(list: { any }, id: string): number?
	for i, item in list do
		if item.id == id then
			return i
		end
	end
	return nil
end

local PARAKEET_LANGUAGES = { "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hr", "hu", "it", "lt", "lv", "mt", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "uk" }
local COHERE_LANGUAGES = { "ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh" }
local answers: { [string]: (arg: any) -> any } = {
	["account.me"] = function()
		return settled(table.clone(me))
	end,
	["dictation.call"] = function(arg: any)
		local v = voice:peek()
		return settled(if arg.op == "status"
			then {
				supported = v.supported,
				models = {
					{ id = "parakeet-ultra-q8", name = "Parakeet Ultra", size = 740363168, memory = 1150000000, installed = true, present = true, marks = { "nvidia", "moondream" }, languages = PARAKEET_LANGUAGES },
					{ id = "cohere-transcribe-2-nano-q6", name = "Cohere Transcribe 2 Nano", size = 447513632, memory = 700000000, installed = false, present = false, clean = true, marks = { "cohere" }, languages = COHERE_LANGUAGES },
					{ id = "cohere-transcribe-2-q6", name = "Cohere Transcribe 2", size = 1864739200, memory = 2200000000, installed = v.cohere == "installed", present = v.cohere ~= "absent", slow = true, clean = true, marks = { "cohere" }, languages = COHERE_LANGUAGES },
				},
			}
			elseif arg.op == "inputs" then {}
			else nil)
	end,
	["account.rename"] = function(name: string)
		local r = change(nil)
		if r.error then
			return r
		end
		local first, rest = string.match(name, "^(%S+)%s*(.*)$")
		me.name, me.first_name, me.last_name = name, first or name, rest or ""
		return settled(table.clone(me))
	end,
	["account.set_title"] = function(title: string)
		local r = change(nil)
		if r.error then
			return r
		end
		me.title = if title ~= "" then title else nil
		return settled(table.clone(me))
	end,
	["account.photo_size"] = function()
		return settled({ w = 1200, h = 800 })
	end,
	["account.set_photo"] = function(arg: any)
		local r = change(nil)
		if r.error then
			return r
		end
		if photo_word:peek() ~= "ok" then
			local word = photo_word:peek()
			photo_word:set("ok")
			return settled(nil, word)
		end
		photo_n += 1
		me.avatar = string.format("https://staging.zeron.sh/auth/avatars/%032x", photo_n)
		last_crop:set({ x = arg.x, y = arg.y, side = arg.side })
		return settled(table.clone(me))
	end,
	["account.photo_file"] = function()
		return settled("assets/favicons/zeron.png")
	end,
	["account.remove_photo"] = function()
		me.avatar = nil
		return settled(table.clone(me))
	end,
	["account.delete"] = function(arg: any)
		local word = delete_word:peek()
		if arg.confirm ~= me.email then
			return settled(nil, "invalid")
		elseif word ~= "ok" then
			return settled(nil, word)
		end
		return settled(true)
	end,
	["account.delete_signed_in"] = function(arg: any)
		local word = step_up_word:peek()
		if arg.confirm ~= me.email then
			return settled(nil, "invalid")
		elseif word == "wait" then
			return waiting()
		elseif word ~= "ok" then
			return settled(nil, word)
		end
		return settled(true)
	end,
	["account.signing_keys"] = function()
		if keys_mode:peek() == "none" then
			return settled({ keys = {}, new_keys = {} })
		end
		local out = {}
		for _, k in signing_keys do
			table.insert(out, table.clone(k))
		end
		return settled({ keys = out, new_keys = { "k_dev" } })
	end,
	["account.revoke_key"] = function(key: string)
		for _, k in signing_keys do
			if k.key == key then
				k.revoked_at = 1793700000
			end
		end
		return settled(true)
	end,
	["account.members"] = function()
		local out = {}
		for _, m in members do
			table.insert(out, table.clone(m))
		end
		return settled(out)
	end,
	["account.invitations"] = function()
		if role:peek() ~= "admin" then
			return settled(nil, "refused")
		end
		local out = {}
		for _, i in invitations do
			table.insert(out, table.clone(i))
		end
		return settled(out)
	end,
	["account.remove_member"] = function(arg: any)
		local r = change(nil)
		if not r.error then
			local at = find(members, arg.id)
			if at then
				table.remove(members, at)
			end
		end
		return r
	end,
	["account.set_role"] = function(arg: any)
		local r = change(nil)
		if not r.error then
			local at = find(members, arg.id)
			if at then
				members[at].role = arg.role
			end
		end
		return r
	end,
	["account.revoke_invite"] = function(arg: any)
		local r = change(nil)
		if not r.error then
			local at = find(invitations, arg.id)
			if at then
				table.remove(invitations, at)
			end
		end
		return r
	end,
	["account.resend_invite"] = function()
		return change(nil)
	end,
	["account.rename_org"] = function()
		return change(nil)
	end,
	["settings.engine"] = function(arg: any)
		local m = arg.method
		if m == "ListModels" then
			return answer_models(arg.params or {})
		end
		if m == "GetAgentModels" or m == "SetAgentModels" then
			return answer_agent_models(m, arg.params or {})
		end
		if m == "GetUsageFallback" or m == "SetUsageFallback" then
			return answer_usage_fallback(m, arg.params or {})
		end
		if m == "GetAgentLaunch" or m == "SetAgentLaunch" then
			log_launch(m, arg.params or {})
			return if m == "GetAgentLaunch" then answer_launch(arg.params or {}) else save_launch(arg.params or {})
		end
		if string.sub(m, 1, 3) == "Set" then
			local r = change(nil)
			if r.error then
				return r
			end
			local get = "Get" .. string.sub(m, 4)
			if m == "SetZeronMcpOnly" or m == "SetCodeMode" or m == "SetNativeSubagents" then
				log(`settings.engine:{m}:{arg.params.harness}:{arg.params.targetDeviceId or ""}`)
			end
			if m == "SetCommitCredit" then
				engine[get] = { enabled = arg.params.enabled, cloud = false }
			elseif m == "SetWorktreeSettings" then
				local w = table.clone(engine[get])
				w.settings = arg.params
				engine[get] = w
			elseif m == "SetTitleSettings" or m == "SetBackgroundSettings" then
				engine[get] = arg.params
			elseif m == "SetZeronMcpOnly" then
				local cur = engine[get]
				local on = table.clone(cur.on)
				local idx = table.find(on, arg.params.harness)
				if arg.params.enabled and not idx then
					table.insert(on, arg.params.harness)
				elseif not arg.params.enabled and idx then
					table.remove(on, idx)
				end
				engine[get] = { supported = cur.supported, on = on }
			elseif m == "SetCodeMode" then
				local cur = engine[get]
				local enabled = table.clone(cur.enabled)
				local idx = table.find(enabled, arg.params.harness)
				if arg.params.enabled and not idx then
					table.insert(enabled, arg.params.harness)
				elseif not arg.params.enabled and idx then
					table.remove(enabled, idx)
				end
				engine[get] = { supported = cur.supported, enabled = enabled }
			end
			return settled(engine[get])
		end
		return settled(engine[m])
	end,
	["notifications.get"] = function()
		if refuse:peek() then
			refuse:set(false)
			return settled(nil, "failed")
		end
		return settled(table.clone(banners))
	end,
	["notifications.set"] = function(arg: any)
		local r = change(nil)
		if not r.error then
			for k, v in arg do
				banners[k] = v
			end
		end
		return r
	end,
	["errors.get"] = function()
		return settled({
			enabled = error_reporting.enabled and not error_reporting.envDisabled,
			envDisabled = error_reporting.envDisabled,
		})
	end,
	["errors.set"] = function(on: any)
		local r = change(nil)
		if r.error then
			return r
		end
		error_reporting.enabled = on == true
		return settled({
			enabled = error_reporting.enabled and not error_reporting.envDisabled,
			envDisabled = error_reporting.envDisabled,
		})
	end,
	["agents.update"] = function(id: any)
		local harness = if type(id) == "table" then id.id else id
		log(`agents.update:{harness or ""}`)
		return settled(nil)
	end,
	["agents.set_update_policy"] = function()
		return settled(nil)
	end,
	["about.check"] = function()
		local next = about_next:peek()
		if next == "pending" then
			return { done = false, after = function() end }
		elseif next ~= "ok" then
			return settled(nil, next)
		end
		return settled({ latest = "0.2.140", available = true })
	end,
	["about.apply"] = function()
		local next = about_next:peek()
		if next == "pending" then
			return { done = false, after = function() end }
		elseif next ~= "ok" then
			return settled(nil, next)
		end
		return settled({ version = "0.2.140" })
	end,
	["fonts.list"] = function()
		return settled({
			{ family = "Fira Code", mono = true },
			{ family = "Inter", mono = false },
			{ family = "JetBrains Mono", mono = true },
			{ family = "Noto Serif", mono = false },
		})
	end,
	["wallpaper.keep"] = function(arg: any)
		local name = string.match(arg.path, "[^/]+$") or arg.path
		return settled({ path = arg.path, name = name, w = 512, h = 512 })
	end,
}

local function detail(arg: any): string
	if type(arg) == "string" then
		return arg
	elseif type(arg) == "table" then
		return arg.id or arg.method or arg.name or arg.path or ""
	elseif type(arg) == "boolean" then
		return tostring(arg)
	end
	return ""
end

local stub = host :: any
stub.call = function(name: string, arg: any?): any
	log(if detail(arg) ~= "" then `{name}:{detail(arg)}` else name)
	local answer = answers[name]
	return if answer then answer(arg) else settled(nil)
end
stub.invoke = function(name: string, arg: any?)
	log(if detail(arg) ~= "" then `{name}:{detail(arg)}` else name)
	if name == "account.cancel_step_up" then
		signed_in_again("cancelled")
	end
end
stub.open_files = function(_opts: any): any
	log("open_files")
	return settled({ { path = "assets/favicons/zeron.png", name = "zeron.png", size = 1, type = "image/png" } })
end

local apis = api :: any
apis.username = function(): any
	log("account.username")
	return settled(nil)
end
apis.check = function(name: string): any
	log(`account.check_username:{name}`)
	return settled({ available = true })
end
apis.card = function(name: string): any
	log(`account.card:{name}`)
	return settled(table.clone(card))
end
apis.orgs = function(): any
	log("account.orgs")
	return settled({ { id = "om_ada", organization_id = "org_1", name = "Analytical Engines", role = role:peek() } })
end
apis.invite = function(_org: string, emails: { string }): any
	log(`account.invite:{#emails}`)
	if refuse:peek() then
		refuse:set(false)
		return settled(nil, "refused")
	end
	local sent, failed = {}, {}
	for _, e in emails do
		if string.find(e, "taken", 1, true) then
			table.insert(failed, { email = e, error = "exists" })
		else
			table.insert(sent, e)
			table.insert(invitations, 1, { id = `inv_{e}`, email = e, state = "pending", created_at = "2026-10-31T10:00:00Z" })
		end
	end
	return settled({ sent = sent, failed = failed })
end
local agents = require("@account/agents")
local function agents_of(target: string?): any
	if target == "cloud" then
		local function one(id: string, name: string, mark: string, group: any, accounts: { any }): any
			group.accounts = accounts
			return {
				id = id,
				name = name,
				mark = mark,
				installed = true,
				can_install = false,
				can_add = true,
				enabled = #accounts > 0,
				version = nil,
				installing = false,
				login = "idle",
				accounts = accounts,
				groups = { group },
			}
		end
		local codex = { { id = "c1", email = "ada@example.com", plan = "Pro", session = 0.1, week = 0.2, active = true } }
		return {
			state = "ready",
			target = target,
			list = {
				one("claude-code", "Claude Code", "claude", { id = "anthropic", name = "Anthropic", login = "Claude Code", key = "Anthropic" }, {}),
				one("codex", "Codex", "openai", { id = "openai", name = "OpenAI", login = "Codex", key = "OpenAI" }, codex),
				one("muse", "Muse Code", "muse", { id = "meta", name = "Meta", login = "Muse Code", key = "Meta" }, {}),
			},
		}
	end
	local name = if target then "Codex" else "Claude Code"
	local id = if target then "codex" else "claude-code"
	local function listed_agent(agent_id: string, agent_name: string, mark: string): any
		return {
			id = agent_id,
			name = agent_name,
			mark = mark,
			installed = true,
			can_install = true,
			enabled = true,
			version = "1.0.0",
			installing = false,
			login = "idle",
			accounts = {},
			fields = launch_fields(agent_id),
		}
	end
	local list = { listed_agent(id, name, if target then "openai" else "claude") }
	if agents_both:peek() then
		table.insert(list, listed_agent(if target then "claude-code" else "codex", if target then "Claude Code" else "Codex", if target then "claude" else "openai"))
	end
	if target == "box" and box_gemini:peek() then
		local gemini = listed_agent("acp.gemini", "Gemini CLI", "")
		gemini.registry = true
		table.insert(list, gemini)
	end
	return {
		state = "ready",
		target = target,
		list = list,
	}
end
local agent_stub = agents :: any
agent_stub.load = function()
	log("agents.load")
	agents.now:set(agents_of(agents.now:peek().target))
end
agent_stub.target = function(device: string?)
	log(`agents.target:{device or ""}`)
	agents.now:set(agents_of(device))
end
local function set_login(id: string, login: string, account: any?)
	local now = table.clone(agents.now:peek())
	local list = {}
	for _, a in now.list do
		local one = table.clone(a)
		if one.id == id then
			one.login = login
			if account then
				one.accounts = { account }
			end
		end
		table.insert(list, one)
	end
	now.list = list
	agents.now:set(now)
end
agent_stub.add_key = function(id: string, provider: string, _key: string, name: string?): any
	log(if name then `agents.add_key:{id}:{provider}:{name}` else `agents.add_key:{id}:{provider}`)
	local p = {}
	function p.after(_self: any, ok: ((any) -> ())?, _bad: ((any) -> ())?)
		if ok then
			ok(nil)
		end
	end
	return p
end
agent_stub.sign_in_to = function(id: string, provider: string)
	log(`agents.sign_in_to:{id}:{provider}`)
end
agent_stub.sign_in = function(id: string)
	log(`agents.sign_in:{id}`)
	set_login(id, "code")
end
agent_stub.cancel = function(id: string)
	log(`agents.cancel:{id}`)
	set_login(id, "idle")
end
agent_stub.complete = function(id: string, code: string)
	log(`agents.complete:{id}:{code}`)
	set_login(id, "idle", { id = "acc_1", email = "ada@example.net", plan = "Max", session = 0.2, week = 0.4, active = true })
end

local function patch_agent(id: string, change: (any) -> ())
	local current = table.clone(agents.now:peek())
	local list = {}
	for _, a in current.list do
		local one = table.clone(a)
		if one.id == id then
			change(one)
		end
		table.insert(list, one)
	end
	current.list = list
	agents.now:set(current)
end

agent_stub.set_enabled = function(id: string, on: boolean)
	log(`agents.set_enabled:{id}:{tostring(on)}`)
	local r = change(nil)
	if r.error then
		return r
	end
	patch_agent(id, function(one: any)
		one.enabled = on
	end)
	return settled(nil)
end

ui.command {
	id = "settings_stub.answer_launch_get",
	title = "Answer the waiting launch load",
	run = function()
		local pending = pending_launch_get
		pending_launch_get = nil
		if pending then
			answer_pending(pending, pending.answer)
		end
	end,
}
ui.command {
	id = "settings_stub.answer_launch_save",
	title = "Answer the waiting launch save",
	run = function()
		answer_launch_save_at(1)
	end,
}
ui.command {
	id = "settings_stub.answer_last_launch_save",
	title = "Answer the newest waiting launch save",
	run = function()
		answer_launch_save_at(#pending_launch_saves)
	end,
}
ui.command {
	id = "settings_stub.answer_agent_models",
	title = "Answer the oldest waiting model choices call",
	run = function()
		local pending = table.remove(pending_agent_models, 1)
		if pending then
			answer_pending(pending, pending.answer)
		end
	end,
}
ui.command {
	id = "settings_stub.answer_last_agent_models",
	title = "Answer the newest waiting model choices call",
	run = function()
		local pending = table.remove(pending_agent_models)
		if pending then
			answer_pending(pending, pending.answer)
		end
	end,
}
ui.command {
	id = "settings_stub.answer_models",
	title = "Answer the waiting model list",
	run = function()
		local pending = pending_models
		pending_models = nil
		if pending then
			answer_pending(pending, pending.answer)
		end
	end,
}

local function claude_launch(): any
	return launch_view({ harness = "claude-code" })
end

ui.command {
	id = "settings_stub.env_elsewhere",
	title = "Remove Claude's token elsewhere",
	run = function()
		local view = claude_launch()
		for i, row in view.env do
			if row.name == "TOKEN" then
				table.remove(view.env, i)
				return
			end
		end
	end,
}

ui.command {
	id = "settings_stub.launch_elsewhere",
	title = "Change Claude's launch elsewhere",
	run = function()
		local view = claude_launch()
		view.binary = "/elsewhere/claude"
		view.args = "--elsewhere"
		view.argsProblem = nil
		view.problem = nil
		view.resolved = { path = "/elsewhere/claude", version = "3.0.0", source = "custom" }
	end,
}

local function launch_problem(kind: string, path: string)
	local view = claude_launch()
	view.binary = path
	view.problem = kind
	view.resolved = { path = path, source = "custom" }
end

ui.command {
	id = "settings_stub.launch_not_found",
	title = "Claude's saved binary is missing",
	run = function()
		launch_problem("not_found", "/missing/claude")
	end,
}
ui.command {
	id = "settings_stub.launch_not_executable",
	title = "Claude's saved binary cannot run",
	run = function()
		launch_problem("not_executable", "/noexec/claude")
	end,
}

ui.command {
	id = "settings_stub.launch_option_problem",
	title = "Claude's saved auto-compact window is refused",
	run = function()
		local view = claude_launch()
		view.options[2].value = "50"
		view.options[2].problem = "out_of_range"
	end,
}

ui.command {
	id = "settings_stub.launch_args_problem",
	title = "Claude's saved arguments are refused",
	run = function()
		local view = claude_launch()
		view.args = "--chrome --print"
		view.argsProblem = { code = "reserved_flag", detail = "--print" }
	end,
}

ui.command {
	id = "settings_stub.codex_sign_in_env",
	title = "Codex has a stored sign-in variable",
	run = function()
		local view = launch_views["|codex"]
		view.env = { { name = "OPENAI_API_KEY", secret = true, value = "sk-stored-value", problem = "use_accounts" } }
	end,
}

ui.command {
	id = "settings_stub.custom_binary",
	title = "An agent's custom binary is missing",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.installed = false
			one.enabled = false
			one.problem = "custom_binary"
			one.version = "1.0.0"
			one.latest = "1.1.0"
		end)
	end,
}
ui.command {
	id = "settings_stub.missing_binary",
	title = "Claude's binary is outside PATH",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.installed = false
			one.enabled = false
			one.problem = nil
			one.version = nil
		end)
	end,
}
ui.command {
	id = "settings_stub.binary_found",
	title = "Claude's chosen binary is found",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.installed = true
			one.enabled = false
			one.problem = nil
			one.version = "1.0.0"
		end)
	end,
}
ui.command {
	id = "settings_stub.custom_binary_on",
	title = "An enabled agent's custom binary is missing",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.installed = false
			one.enabled = true
			one.problem = "custom_binary"
			one.version = "1.0.0"
		end)
	end,
}
ui.command {
	id = "settings_stub.agent_off",
	title = "Claude is off",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.enabled = false
		end)
	end,
}

ui.command {
	id = "settings_stub.empty_problem",
	title = "An agent has no problem",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.problem = ""
		end)
	end,
}
ui.command {
	id = "settings_stub.no_problem_field",
	title = "An agent's record has no problem field",
	run = function()
		patch_agent("claude-code", function(one: any)
			one.problem = nil
		end)
	end,
}

local sessions_stub = require("@account/sessions") :: any
sessions_stub.rename_device = function(id: string, name: string): any
	log(`sessions.rename_device:{id}:{name}`)
	return change(nil)
end

local auths = auth :: any
auths.sign_out = function(done: (() -> ())?)
	log("account.sign_out")
	auth.account:set({ state = "signed_out", env = "staging" } :: any)
	if done then
		done()
	end
end

ui.command {
	id = "settings_stub.restoring",
	title = "The engine hasn't answered yet",
	run = function()
		auth.account:set({ state = "restoring", env = "staging" } :: any)
	end,
}
ui.command {
	id = "settings_stub.signed_out",
	title = "The engine says signed out",
	run = function()
		auth.account:set({ state = "signed_out", env = "staging" } :: any)
	end,
}

ui.command {
	id = "settings_stub.member_joins",
	title = "A member joins",
	run = function()
		table.insert(members, { id = "om_edsger", name = "Edsger Dijkstra", email = "edsger@example.net", role = "member" })
		local at = find(invitations, "inv_1")
		if at then
			table.remove(invitations, at)
		end
		local store = require("@app/screens/settings/store")
		store.load_members()
		store.load_invitations()
	end,
}
ui.command {
	id = "settings_stub.signed_in_again",
	title = "Signed in again in the browser",
	run = function()
		signed_in_again(nil)
	end,
}
ui.command {
	id = "settings_stub.sign_in",
	title = "Signed in",
	run = function()
		auth.account:set({
			state = "signed_in",
			env = "staging",
			user = { id = "user_ada", email = "ada@example.net", first_name = "Ada" },
			organization_id = "org_1",
		} :: any)
	end,
}
ui.command {
	id = "settings_stub.open_account",
	title = "Open Settings' old Account page",
	run = function()
		require("@app/screens/shell/route").settings("account")
	end,
}
local window_theme = ui.state("settings_stub_window_theme", {} :: { [string]: any })
ui.command {
	id = "settings_stub.read_theme",
	title = "Read the window's theme",
	run = function()
		local t = require("@ds/look").window_theme() or {}
		window_theme:set({
			accent = t.accent,
			keyword = t["zeron.syntax.keyword"],
			body = t["font.size.md"],
			window = t["zeron.window"],
			sans = t["font.sans"],
			mono = t["font.mono"],
			secondary = t["text.secondary"],
			tertiary = t["text.tertiary"],
			page_bg = t["zeron.inset.bg"],
			page_edge = t["zeron.inset.edge"],
			working_dot = t["zeron.status.dot.working"],
			working = t["zeron.status.working"],
			find = t["zeron.editor.match"],
			file_token = t["zeron.composer.token.file"],
			marker = t["zeron.prose.marker"],
			link = require("@ds/look").accented_ink(nil)(),
			accented_ink = ui.theme.get("zeron.accented.ink"),
			accent_ink = ui.theme.get("accent"),
		})
	end,
}
ui.command {
	id = "settings_stub.refuse_next",
	title = "Refuse the next change",
	run = function()
		refuse:set(true)
	end,
}
ui.command {
	id = "settings_stub.error_reporting_env_disabled",
	title = "Error reporting disabled by env",
	run = function()
		error_reporting.envDisabled = true
	end,
}
ui.command {
	id = "settings_stub.not_admin",
	title = "Not an admin",
	run = function()
		role:set("member")
	end,
}

require("./cloud_stub")
require("./registry_stub")

local set_key_before = agent_stub.set_key
agent_stub.set_key = function(id: string, var: string, value: string, done: (() -> ())?)
	set_key_before(id, var, value)
	local view = launch_view({ harness = id, targetDeviceId = agents.now:peek().target })
	local env = {}
	for _, row in view.env or {} do
		if row.name ~= var then
			table.insert(env, row)
		end
	end
	table.insert(env, { name = var, secret = true, value = value })
	view.env = env
	if done then
		done()
	end
end

return M
