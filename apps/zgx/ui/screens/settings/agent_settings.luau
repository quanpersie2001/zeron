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

local function trimmed(text: string): string
	return string.match(text, "^%s*(.-)%s*$") or ""
end

local function rename_open(id: string): State<boolean>
	return ui.state(`settings_agent_rename_open_{id}`, false)
end

local function rename_text(id: string): State<string>
	return ui.state(`settings_agent_rename_text_{id}`, "")
end

local function rename_error(id: string): State<string>
	return ui.state(`settings_agent_rename_error_{id}`, "")
end

local function rename_busy(id: string): State<boolean>
	return ui.state(`settings_agent_rename_busy_{id}`, false)
end

local function can_rename(id: string): boolean
	local a = find_agent(id)
	return own(id) and a ~= nil and a.can_rename == true and not cx().on_cloud()
end

local function rename_problem(err: any): string
	local m = if type(err) == "table" then err.message else tostring(err)
	if m == "outdated" then
		return ui.t("settings.providers.runtime.outdated", { device = cx().device_name() }):get()
	end
	if m == "offline" then
		return ui.t("settings.providers.add.failed_offline", { device = cx().device_name() }):get()
	end
	return m or ""
end

local function save_rename(id: string)
	local a = find_agent(id)
	local entry = if a then string.match(a.id, "^acp%.(.+)$") else nil
	local name = trimmed(rename_text(id):peek())
	if not a or not entry or name == "" or name == a.name or rename_busy(id):peek() then
		return
	end
	rename_busy(id):set(true)
	rename_error(id):set("")
	registry.rename_own(entry, name):after(function()
		rename_busy(id):set(false)
		rename_open(id):set(false)
	end, function(err: any)
		rename_busy(id):set(false)
		rename_error(id):set(rename_problem(err))
	end)
end

local function rename_row(id: string): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.rename.label"),
		description = ui.t("settings.providers.rename.description"),
		control = ds.Button {
			ui.t("settings.providers.rename.action"),
			tone = "secondary",
			size = "sm",
			on_click = function()
				local a = find_agent(id)
				if not a then
					return
				end
				rename_text(id):set(a.name)
				rename_error(id):set("")
				rename_open(id):set(true)
			end,
		},
	}
end

local function rename_dialog(id: string): Node
	return ds.Dialog {
		open = rename_open(id),
		size = "sm",
		hold = function(): boolean
			return rename_busy(id):get()
		end,
		title = function(): string
			local a = find_agent(id)
			return ui.t("settings.providers.rename.title", { name = if a then a.name else id }):get()
		end,
		body = ui.t("settings.providers.rename.body"),
		confirm = {
			label = ui.t("common.save"),
			keep_open = true,
			busy = function(): boolean
				return rename_busy(id):get()
			end,
			disabled = function(): boolean
				local a = find_agent(id)
				local name = trimmed(rename_text(id):get())
				return rename_busy(id):get() or name == "" or (a ~= nil and name == a.name)
			end,
			on_click = function()
				save_rename(id)
			end,
		},
		ds.TextField {
			value = rename_text(id),
			name = ui.t("settings.providers.rename.field"),
			placeholder = ui.t("settings.providers.rename.placeholder"),
			w_full = true,
			autofocus = true,
			select_on_focus = true,
			disabled = function(): boolean
				return rename_busy(id):get()
			end,
			error = function(): string?
				local e = rename_error(id):get()
				return if e == "" then nil else e
			end,
			on_commit = function()
				save_rename(id)
			end,
		},
	}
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

local function update_row(): Node
	return ds.Settings.Row {
		label = ui.t("settings.providers.env_vars.label"),
		description = function(): string
			return ui.t("settings.providers.runtime.outdated", { device = cx().device_name() }):get()
		end,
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

local function rows(id: string, nav: add_agent.Nav, c: Controls): Node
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
				return from_registry(id) and not agents.runtime_agent(id)
			end, update_row()),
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
			return can_rename(id)
		end, ds.Settings.Group {
			search.anchor("agent_rename", rename_row(id)),
		}),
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
	local function runtime_available(): boolean
		return agents.runtime_agent(id) and not cx().on_cloud()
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
		}
	end
	local function body(kind: string): Node
		if kind == "runtime" then
			return agent_runtime.view(id, cx())
		elseif kind == "models" then
			return search.anchor("models", agent_models.view(id, cx()))
		end
		return rows(id, nav, c)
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
	return ui.column {
		w_full = true,
		add_agent.sub_page(
			add_agent.back(ui.t("settings.providers.title"), "agents", nav),
			ui.presence(function(): string
				return availability(id)
			end, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" })
		),
		rename_dialog(id),
	}
end

return M
