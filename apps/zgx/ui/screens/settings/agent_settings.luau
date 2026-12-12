-- Settings → Providers → an agent's settings: its engine switches, completion, updates, environment and removal

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local agents = require("@account/agents")
local toast = require("@ds/toast")
local prefs = require("@app/screens/settings/prefs")
local registry = require("@account/registry")
local add_agent = require("@app/screens/settings/add_agent")
local search = require("@app/screens/settings/search")
local agent_runtime = require("@app/screens/settings/agent_runtime")
local agent_models = require("@app/screens/settings/agent_models")

local M = {}

type Context = {
	shown_device: () -> string?,
	device_name: () -> string,
	on_cloud: () -> boolean,
	engine_params: (params: { [string]: any }) -> { [string]: any },
	picker: () -> Node,
	current: (id: string) -> boolean,
	remote: (() -> boolean)?,
}

local context: Context? = nil

function M.setup(c: Context)
	context = c
end

local function cx(): Context
	local c = context
	assert(c ~= nil, "agent settings used before setup")
	return c :: Context
end

type Subagents = { switchable: { string }, off: { string } }
type CodeModes = { supported: { string }, enabled: { string } }
type ZeronOnly = { supported: { string }, on: { string } }

local function device_key(device: string?): string
	return device or "<here>"
end

local function subagents(id: string): State<Subagents?>
	return ui.state(`settings_agent_subagents_{id}`, nil :: Subagents?)
end

local function subagents_device(id: string): State<string>
	return ui.state(`settings_agent_subagents_device_{id}`, "")
end

local function code_modes(id: string): State<CodeModes?>
	return ui.state(`settings_agent_code_modes_{id}`, nil :: CodeModes?)
end

local function code_modes_device(id: string): State<string>
	return ui.state(`settings_agent_code_modes_device_{id}`, "")
end

local function zeron_only(id: string): State<ZeronOnly?>
	return ui.state(`settings_agent_zeron_mcp_only_{id}`, nil :: ZeronOnly?)
end

local function zeron_only_device(id: string): State<string>
	return ui.state(`settings_agent_zeron_mcp_only_device_{id}`, "")
end

local function entered_device(id: string): State<string>
	return ui.state(`settings_agent_entered_device_{id}`, "")
end

local function tab(id: string): State<string>
	return ui.state(`settings_agent_tab_{id}`, "general")
end

local function env_loaded(id: string): State<string>
	return ui.state(`settings_agent_env_loaded_{id}`, "")
end

local function current(id: string, device: string): boolean
	local c = cx()
	return c.current(id) and device_key(c.shown_device()) == device
end

local function find_agent(id: string): agents.Agent?
	for _, a in agents.now:get().list do
		if a.id == id then
			return a
		end
	end
	return nil
end

local function load_subagents(id: string)
	local c = cx()
	local device = device_key(c.shown_device())
	local into = subagents(id)
	local loaded = subagents_device(id)
	if loaded:peek() ~= device then
		into:set(nil)
	end
	host.call("settings.engine", { method = "GetNativeSubagents", params = c.engine_params({}) }):after(function(v: any)
		if not current(id, device) then
			return
		end
		loaded:set(device)
		into:set({ switchable = v.switchable or {}, off = v.off or {} })
	end, function()
		if current(id, device) then
			loaded:set("")
			into:set(nil)
		end
	end)
end

local function load_code_modes(id: string)
	local c = cx()
	local device = device_key(c.shown_device())
	local into = code_modes(id)
	local loaded = code_modes_device(id)
	if loaded:peek() ~= device then
		into:set(nil)
	end
	host.call("settings.engine", { method = "GetCodeMode", params = c.engine_params({}) }):after(function(v: any)
		if not current(id, device) then
			return
		end
		loaded:set(device)
		into:set({ supported = v.supported or {}, enabled = v.enabled or {} })
	end, function()
		if current(id, device) then
			loaded:set("")
			into:set(nil)
		end
	end)
end

local function load_zeron_only(id: string)
	local c = cx()
	local device = device_key(c.shown_device())
	local into = zeron_only(id)
	local loaded = zeron_only_device(id)
	if loaded:peek() ~= device then
		into:set(nil)
	end
	host.call("settings.engine", { method = "GetZeronMcpOnly", params = c.engine_params({}) }):after(function(v: any)
		if not current(id, device) then
			return
		end
		loaded:set(device)
		into:set({ supported = v.supported or {}, on = v.on or {} })
	end, function()
		if current(id, device) then
			loaded:set("")
			into:set(nil)
		end
	end)
end

local function load_all(id: string)
	load_subagents(id)
	load_code_modes(id)
	load_zeron_only(id)
end

function M.visit(id: string, which: string?)
	entered_device(id):set("")
	env_loaded(id):set("")
	tab(id):set(which or "general")
	agent_runtime.reload(id)
end

local function has(list: { string }?, id: string): boolean
	return list ~= nil and table.find(list, id) ~= nil
end

local function switchable(id: string): boolean
	local a, s = find_agent(id), subagents(id):get()
	return a ~= nil and s ~= nil and has(s.switchable, a.id)
end

local function supports_code_mode(id: string): boolean
	local a, c = find_agent(id), code_modes(id):get()
	return a ~= nil and c ~= nil and has(c.supported, a.id)
end

local function supports_mcp_only(id: string): boolean
	local a, z = find_agent(id), zeron_only(id):get()
	return a ~= nil and z ~= nil and has(z.supported, a.id)
end

local function from_registry(id: string): boolean
	local a = find_agent(id)
	return a ~= nil and (a :: any).registry == true
end

local function own(id: string): boolean
	return string.sub(id, 1, 8) == "acp.own."
end

local function agent_installed(id: string): boolean
	local a = find_agent(id)
	return a ~= nil and a.installed
end

local function save_failed()
	toast.show { title = ui.t("settings.engine.couldnt_save"):get(), tone = "danger" }
end

local function native_row(id: string, native: State<boolean>): Node
	return ui.div {
		w_full = true,
		opacity = function()
			return if switchable(id) then 1 else "$zeron.disabled"
		end,
		disabled = function()
			return not switchable(id)
		end,
		ds.Settings.Row {
			label = ui.t("settings.providers.native_subagents.label"),
			description = ui.t("settings.providers.native_subagents.description"),
			control = ds.Switch {
				value = native,
				label = ui.t("settings.providers.native_subagents.label"),
				on_change = function(on: boolean)
					local a = find_agent(id)
					if not a then
						return
					end
					local c = cx()
					local device = device_key(c.shown_device())
					host.call("settings.engine", { method = "SetNativeSubagents", params = c.engine_params({ harness = a.id, enabled = on }) }):after(function(v: any)
						if not current(id, device) then
							return
						end
						if v and v.switchable then
							subagents(id):set({ switchable = v.switchable, off = v.off or {} })
						end
					end, function()
						if current(id, device) then
							native:set(not on)
							save_failed()
						end
					end)
				end,
			},
		},
	}
end

local function code_mode_row(id: string, code_mode: State<boolean>): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.code_mode.label"),
		description = ui.t("settings.providers.code_mode.description"),
		control = ds.Switch {
			value = code_mode,
			label = ui.t("settings.providers.code_mode.label"),
			on_change = function(on: boolean)
				local a = find_agent(id)
				if not a then
					return
				end
				local c = cx()
				local device = device_key(c.shown_device())
				host.call("settings.engine", { method = "SetCodeMode", params = c.engine_params({ harness = a.id, enabled = on }) }):after(function(v: any)
					if not current(id, device) then
						return
					end
					if v and v.supported then
						code_modes(id):set({ supported = v.supported, enabled = v.enabled or {} })
					end
				end, function()
					if current(id, device) then
						code_mode:set(not on)
						save_failed()
					end
				end)
			end,
		},
	}
end

local function mcp_only_row(id: string, mcp_only: State<boolean>): Node
	return ui.div {
		w_full = true,
		opacity = function()
			return if supports_mcp_only(id) then 1 else "$zeron.disabled"
		end,
		disabled = function()
			return not supports_mcp_only(id)
		end,
		ds.Settings.Row {
			label = ui.t("settings.providers.zeron_mcp_only.label"),
			description = function(): string
				local a = find_agent(id)
				local name = if a then a.name else ""
				return if supports_mcp_only(id)
					then ui.t("settings.providers.zeron_mcp_only.description", { name = name }):get()
					else ui.t("settings.providers.zeron_mcp_only.unavailable", { name = name }):get()
			end,
			control = ds.Switch {
				value = mcp_only,
				label = ui.t("settings.providers.zeron_mcp_only.label"),
				on_change = function(on: boolean)
					local a = find_agent(id)
					if not a then
						return
					end
					local c = cx()
					local device = device_key(c.shown_device())
					host.call("settings.engine", { method = "SetZeronMcpOnly", params = c.engine_params({ harness = a.id, enabled = on }) }):after(function(v: any)
						if not current(id, device) then
							return
						end
						if v and v.supported then
							zeron_only(id):set({ supported = v.supported, on = v.on or {} })
						end
					end, function()
						if current(id, device) then
							mcp_only:set(not on)
							save_failed()
						end
					end)
				end,
			},
		},
	}
end

local function completion(id: string, key: "dollar" | "separate"): (on: boolean) -> ()
	return function(on: boolean)
		local a = find_agent(id)
		if a then
			prefs.set_completion(a.id, key, on)
		end
	end
end

local function POLICIES(): { any }
	return {
		{ value = "notify", label = ui.t("settings.providers.policy.notify"):get() },
		{ value = "auto-when-idle", label = ui.t("settings.providers.policy.auto"):get() },
		{ value = "off", label = ui.t("settings.providers.policy.off"):get() },
	}
end

local POLICY_NOTE: { [string]: string } = {
	notify = "settings.providers.policy.notify_note",
	["auto-when-idle"] = "settings.providers.policy.auto_note",
	off = "settings.providers.policy.off_note",
}

local function updates_row(id: string, policy: State<string>): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.updates"),
		description = function()
			local note = POLICY_NOTE[policy:get()]
			return if note then ui.t(note):get() else ""
		end,
		control = ds.Select {
			value = policy,
			name = ui.t("settings.providers.update_policy.label"),
			size = "sm",
			w = 148,
			options = POLICIES,
			on_change = function(v: string)
				local a = find_agent(id)
				if a then
					host.call("agents.set_update_policy", { id = a.id, policy = v }):after(function() end, function()
						save_failed()
					end)
				end
			end,
		},
	}
end

local function env_ready(id: string): State<boolean>
	return ui.state(`settings_agent_env_ready_{id}`, false)
end

local function env_row(id: string, env: State<string>, env_error: State<string>, flush: () -> ()): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.add.env.label"),
		description = function(): string
			return ui.t("settings.providers.add.env.description", { device = cx().device_name() }):get()
		end,
		stacked = true,
		control = ui.column {
			w_full = true,
			ui.show(function()
				return env_ready(id):get()
			end, ds.TextArea {
				value = env,
				name = ui.t("settings.providers.add.env.label"),
				placeholder = "OPENAI_API_KEY=sk-…",
				mono = true,
				rows = 2,
				max_rows = 6,
				w_full = true,
				on_blur = flush,
				error = function(): string?
					local e = env_error:get()
					return if e == "" then nil else e
				end,
			}),
			ui.show(function()
				return not env_ready(id):get() and env_error:get() ~= ""
			end, ui.row {
				gap = "$space.2",
				ui.text { env_error, color = "$danger" },
				ds.Button { ui.t("common.retry"), tone = "secondary", on_click = function()
					env_loaded(id):set("")
				end },
			}),
		},
	}
end

local function remove_row(id: string, nav: add_agent.Nav): Node
	return ds.Settings.Row {
		label = function(): string
			return ui.t("settings.providers.add.remove_row", { device = cx().device_name() }):get()
		end,
		description = ui.t("settings.providers.add.remove_row_description"),
		danger = true,
		control = ds.Button {
			ui.t("settings.providers.add.remove"),
			tone = "danger",
			size = "sm",
			on_click = function()
				local a = find_agent(id)
				local l = if a then registry.of_harness(a.id) else nil
				if not (a and l) then
					return
				end
				local name = a.name
				nav.go("agents")
				registry.remove(l.id):after(function() end, function()
					toast.show { title = ui.t("settings.providers.add.couldnt_remove", { name = name }):get(), tone = "danger" }
				end)
			end,
		},
	}
end

local later = ds.Settings.Later

type Controls = {
	native: State<boolean>,
	code_mode: State<boolean>,
	policy: State<string>,
	dollar: State<boolean>,
	separate: State<boolean>,
	mcp_only: State<boolean>,
}

local function controls(id: string): Controls
	local c: Controls = {
		native = ui.state(`settings_agent_native_{id}`, true),
		code_mode = ui.state(`settings_agent_code_mode_{id}`, false),
		policy = ui.state(`settings_agent_policy_{id}`, "notify"),
		dollar = ui.state(`settings_agent_dollar_{id}`, true),
		separate = ui.state(`settings_agent_separate_{id}`, true),
		mcp_only = ui.state(`settings_agent_mcp_only_{id}`, false),
	}
	ui.effect(function()
		local a = find_agent(id)
		local s = subagents(id):get()
		local modes = code_modes(id):get()
		local z = zeron_only(id):get()
		if a then
			c.native:set(not (s ~= nil and has(s.off, a.id)))
			c.code_mode:set(modes ~= nil and has(modes.enabled, a.id))
			c.policy:set((a :: any).update_policy or "notify")
			c.mcp_only:set(z ~= nil and has(z.on, a.id))
			local completion_now = prefs.completion(a.id)
			c.dollar:set(completion_now.dollar)
			c.separate:set(completion_now.separate)
		end
	end)
	return c
end

type EnvWriter = {
	rid: string,
	device: string,
	target: string?,
	wanted: string,
	sent: string?,
	pending: boolean,
	in_flight: boolean,
	edits: number,
}

local env_writers: { [string]: EnvWriter } = {}

local function mask_saved_secrets(text: string, draft: string): string
	local replacements = {}
	for _, line in string.split(text, "\n") do
		local name = line:match("^%s*secret %s*([%w_]+)%s*=")
		if name then
			replacements[line] = `secret {name}`
		end
	end
	return (draft:gsub("[^\n]+", replacements))
end

local function env_states(id: string): (State<string>, State<string>, () -> ())
	local env = ui.state(`settings_agent_env_{id}`, "")
	local env_error = ui.state(`settings_agent_env_error_{id}`, "")
	local active: EnvWriter? = nil
	local function registry_id(): string?
		local a = find_agent(id)
		local l = if a and (a :: any).registry then registry.of_harness(a.id) else nil
		return if l then l.id else nil
	end
	local function flush(p: EnvWriter)
		if p.in_flight or not p.pending then
			return
		end
		local text = p.wanted
		p.sent = text
		p.pending = false
		p.in_flight = true
		local function settled(err: any)
			p.in_flight = false
			local draft = p.wanted
			if err then
				p.sent = nil
			elseif text:find("secret ", 1, true) then
				p.sent = mask_saved_secrets(text, text)
				p.wanted = mask_saved_secrets(text, draft)
				if env:peek() == draft and env_loaded(id):peek() == `{p.device}|{p.rid}` then
					env:set(p.wanted)
				end
			end
			if draft == text and registry_id() == p.rid and current(id, p.device) then
				env_error:set(if not err then "" elseif type(err) == "table" and err.message ~= "offline" then err.message else ui.t("settings.engine.couldnt_save"):get())
			end
			flush(p)
		end
		registry.env_set(p.rid, text, p.target or ""):after(function()
			settled(nil)
		end, settled)
	end
	local function flush_pending()
		if active then
			flush(active)
		end
	end
	ui.on_cleanup(flush_pending)
	ui.effect(function()
		local target = cx().shown_device()
		local device = device_key(target)
		local rid = registry_id()
		if active and (active.device ~= device or active.rid ~= rid) then
			flush_pending()
			active = nil
		end
		if not rid then
			return
		end
		local key = `{device}|{rid}`
		local p = env_writers[key]
		active = p
		if env_loaded(id):get() == key then
			return
		end
		env_loaded(id):set(key)
		env_error:set("")
		if p and (p.in_flight or p.pending) then
			env_ready(id):set(true)
			env:set(p.wanted)
			return
		end
		local fresh: EnvWriter = { rid = rid, target = target, device = device, wanted = "", sent = "", pending = false, in_flight = false, edits = 0 }
		env_writers[key] = fresh
		active = fresh
		env_ready(id):set(false)
		env:set("")
		registry.env_get(rid):after(function(text: string)
			if not current(id, device) or registry_id() ~= rid or env_writers[key] ~= fresh or fresh.edits ~= 0 then
				return
			end
			fresh.sent = text
			fresh.wanted = text
			env:set(text)
			env_ready(id):set(true)
		end, function(err: any)
			if current(id, device) and registry_id() == rid and env_writers[key] == fresh then
				env_error:set(if type(err) == "table" and err.message ~= "offline" then err.message else ui.t("settings.providers.add.env.failed"):get())
			end
		end)
	end)
	ui.effect(function()
		local text = env:get()
		local p = active
		if not p or not env_ready(id):peek() or text == p.wanted or env_writers[`{p.device}|{p.rid}`] ~= p or not current(id, p.device) then
			return
		end
		p.wanted = text
		p.pending = text ~= p.sent
		p.edits += 1
		local mine = p.edits
		ui.after(700, function()
			if p.edits == mine then
				flush(p)
			end
		end)
	end)
	return env, env_error, flush_pending
end

local function rows(id: string, nav: add_agent.Nav, c: Controls, env: State<string>, env_error: State<string>, flush_env: () -> ()): Node
	local function dollar_row(): Node
		return search.anchor("skills_dollar", ds.Settings.Row {
			label = ui.t("settings.providers.skills_dollar.label"),
			description = ui.t("settings.providers.skills_dollar.description"),
			control = ds.Switch { value = c.dollar, label = ui.t("settings.providers.skills_dollar.label"), on_change = completion(id, "dollar") },
		})
	end
	local function tail(installed: boolean): Node
		return ui.column {
			w_full = true,
			search.anchor("skills_separate", ds.Settings.Row {
				label = ui.t("settings.providers.skills_separate.label"),
				description = ui.t("settings.providers.skills_separate.description"),
				control = ds.Switch { value = c.separate, label = ui.t("settings.providers.skills_separate.label"), on_change = completion(id, "separate") },
			}),
			later(function()
				return installed and not own(id) and not cx().on_cloud()
			end, search.anchor("update_policy", updates_row(id, c.policy))),
			later(function()
				return from_registry(id)
			end, env_row(id, env, env_error, flush_env)),
			later(function()
				return from_registry(id)
			end, remove_row(id, nav)),
		}
	end
	local function group(installed: boolean): Node
		if not installed then
			return ds.Settings.Group {
				dollar_row(),
				tail(false),
			}
		end
		return ds.Settings.Group {
			ui.column {
				w_full = true,
				search.anchor("native_subagents", native_row(id, c.native)),
				later(function()
					return supports_code_mode(id)
				end, search.anchor("code_mode", code_mode_row(id, c.code_mode))),
			},
			search.anchor("zeron_mcp_only", mcp_only_row(id, c.mcp_only)),
			dollar_row(),
			tail(true),
		}
	end
	return ui.column {
		w_full = true,
		ui.show(function()
			return agent_installed(id)
		end, group(true)),
		ui.show(function()
			return not agent_installed(id)
		end, group(false)),
	}
end

local function settings_page(id: string, nav: add_agent.Nav): Node
	local first = find_agent(id)
	local fallback = if first then first.name else id
	local c = controls(id)
	local env, env_error, flush_env = env_states(id)
	agent_runtime.watch(id, cx())
	local function runtime_available(): boolean
		local device = cx().shown_device()
		local known = type(agents.runtime_fields(id, device)) == "table"
		return (agents.runtime_agent(id, device) or not known) and not cx().on_cloud()
	end
	local function models_available(): boolean
		return not cx().on_cloud()
	end
	ui.effect(function()
		local now = tab(id):get()
		if (now == "runtime" and not runtime_available()) or (now == "models" and not models_available()) then
			tab(id):set("general")
		end
	end)
	local function tabs_kind(): string
		local r, m = runtime_available(), models_available()
		if r and m then
			return "both"
		elseif r then
			return "runtime"
		elseif m then
			return "models"
		end
		return "none"
	end
	local function tab_bar(kind: string): Node
		local options: { any } = {
			{ value = "general", label = ui.t("settings.providers.runtime.general") },
		}
		if kind == "both" or kind == "runtime" then
			table.insert(options, { value = "runtime", label = ui.t("settings.providers.runtime.tab") })
		end
		if kind == "both" or kind == "models" then
			table.insert(options, { value = "models", label = ui.t("settings.providers.models.tab") })
		end
		return ds.Tabs {
			value = tab(id),
			label = ui.t("settings.providers.runtime.tabs"),
			options = options,
			on_change = function(_: any)
				flush_env()
			end,
		}
	end
	local function body(kind: string): Node
		if kind == "runtime" then
			return agent_runtime.view(id, cx())
		elseif kind == "models" then
			return search.anchor("models", agent_models.view(id, cx()))
		end
		return rows(id, nav, c, env, env_error, flush_env)
	end
	return ds.Settings.Page {
		title = function(): string
			local a = find_agent(id)
			return if a then a.name else fallback
		end,
		description = function(): string
			return if cx().on_cloud()
				then ui.t("settings.providers.dialog_body_cloud"):get()
				else ui.t("settings.providers.dialog_body", { device = cx().device_name() }):get()
		end,
		trail = cx().picker(),
		trail_top = true,
		ui.column {
			w_full = true,
			gap = "$space.4",
			ui.show(function(): boolean
				return tabs_kind() ~= "none"
			end, ui.presence(tabs_kind, tab_bar, { w_full = true })),
			ui.presence(function(): string
				local now = tab(id):get()
				if now == "runtime" and runtime_available() then
					return "runtime"
				elseif now == "models" and models_available() then
					return "models"
				end
				return "general"
			end, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" }),
		},
	}
end

local function availability(id: string): string
	if find_agent(id) then
		return "found"
	end
	return if agents.now:get().state == "looking" then "looking" else "gone"
end

local function missing(): Node
	return ds.EmptyState {
		icon = "search",
		title = function(): string
			return ui.t("settings.providers.settings_gone_title", { device = cx().device_name() }):get()
		end,
		body = ui.t("settings.providers.settings_gone_body"),
		size = "sm",
	}
end

function M.page(id: string, nav: add_agent.Nav): Node
	ui.effect(function()
		local device = device_key(cx().shown_device())
		if entered_device(id):peek() ~= device then
			entered_device(id):set(device)
			load_all(id)
		end
	end)
	local function body(kind: string): Node
		if kind == "found" then
			return settings_page(id, nav)
		elseif kind == "looking" then
			return ds.ProviderCard.Loading()
		end
		return missing()
	end
	return add_agent.sub_page(
		add_agent.back(ui.t("settings.providers.title"), "agents", nav),
		ui.presence(function(): string
			return availability(id)
		end, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
	)
end

return M
