-- Settings → Providers → an agent's settings: its engine switches, completion, updates, environment and removal

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local search_card = require("@ds/search_card")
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

local function tab(id: string): State<string>
	return ui.state(`settings_agent_tab_{id}`, "general")
end

local agent_by_id = ui.computed(function(): { [string]: agents.Agent }
	local out = {}
	for _, agent in agents.now:get().list do out[agent.id] = agent end
	return out
end)

local function find_agent(id: string): agents.Agent?
	return agent_by_id:get()[id]
end

function M.visit(id: string, which: string?)
	tab(id):set(which or "general")
	agent_runtime.reload(id)
end

local function own(id: string): boolean
	return string.sub(id, 1, 8) == "acp.own."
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

local function rename_row(id: string): Node
	local open, busy = ui.use_state(false), ui.use_state(false)
	local text, problem = ui.use_state(""), ui.use_state("")
	local function saving(): boolean
		return busy:get()
	end
	local function name(): string
		local a = find_agent(id)
		return if a then a.name else id
	end
	local function draft(): string
		return string.match(text:get(), "^%s*(.-)%s*$") or ""
	end
	local function disabled(): boolean
		return saving() or draft() == "" or draft() == name()
	end
	local function save()
		if disabled() or not can_rename(id) then
			return
		end
		busy:set(true)
		problem:set("")
		registry.rename_own(string.sub(id, 5), draft()):after(function()
			busy:set(false)
			open:set(false)
		end, function(err: any)
			busy:set(false)
			problem:set(rename_problem(err))
		end)
	end
	return ui.column {
		w_full = true,
		search.anchor("agent_rename", ds.Settings.Row {
			label = ui.t("settings.providers.rename.label"),
			description = ui.t("settings.providers.rename.description"),
			control = ds.Button {
				ui.t("settings.providers.rename.action"),
				tone = "secondary",
				size = "sm",
				on_click = function()
					text:set(name())
					problem:set("")
					open:set(true)
				end,
			},
		}),
		ds.Dialog {
			open = open,
			size = "sm",
			hold = saving,
			title = ui.t("settings.providers.rename.title", { name = name }),
			body = ui.t("settings.providers.rename.body"),
			confirm = {
				label = ui.t("common.save"),
				keep_open = true,
				busy = saving,
				disabled = disabled,
				on_click = save,
			},
			ds.TextField {
				value = text,
				name = ui.t("settings.providers.rename.field"),
				placeholder = ui.t("settings.providers.rename.placeholder"),
				w_full = true,
				autofocus = true,
				select_on_focus = true,
				disabled = saving,
				error = function(): string?
					return if problem:get() ~= "" then problem:get() else nil
				end,
				on_commit = save,
			},
		},
	}
end

local function save_failed()
	toast.show { title = ui.t("settings.engine.couldnt_save"):get(), tone = "danger" }
end

-- Read once per device, not on every tab switch. Native subagents report the
-- agents switched off; the other two lists report the agents switched on.
type Toggle = { value: State<boolean>, supported: State<boolean>, change: (boolean) -> () }

local function engine_toggle(id: string, method: string, flag: string): Toggle
	local c = cx()
	local value = ui.use_state(flag == "off")
	local supported = ui.use_state(false)
	local offered = if flag == "off" then "switchable" else "supported"
	local function apply(v: any)
		supported:set(v ~= nil and table.find(v[offered] or {}, id) ~= nil)
		local listed = v ~= nil and table.find(v[flag] or {}, id) ~= nil
		value:set(if flag == "off" then not listed else listed)
	end
	local function current(device: string?): boolean
		return c.current(id) and c.shown_device() == device
	end
	local loaded: string? = nil
	ui.effect(function()
		local picked = c.shown_device()
		local key = picked or "<here>"
		if loaded == key then
			return
		end
		loaded = key
		apply(nil)
		host.call("settings.engine", { method = "Get" .. method, params = c.engine_params({}) }):after(function(v: any)
			if current(picked) then
				apply(v)
			end
		end, function() end)
	end)
	local function change(on: boolean)
		local picked = c.shown_device()
		local params = c.engine_params({ harness = id, enabled = on })
		host.call("settings.engine", { method = "Set" .. method, params = params }):after(function(v: any)
			if current(picked) and v and v[offered] then
				apply(v)
			end
		end, function()
			if current(picked) then
				value:set(not on)
				save_failed()
			end
		end)
	end
	return { value = value, supported = supported, change = change }
end

local function toggle_row(key: string, toggle: Toggle, description: (() -> string)?): Node
	local label = ui.t(`settings.providers.{key}.label`)
	return search.anchor(key, ds.Settings.Row {
		label = label,
		description = description or ui.t(`settings.providers.{key}.description`),
		disabled = function(): boolean
			return not toggle.supported:get()
		end,
		control = ds.Switch { value = toggle.value, label = label, on_change = toggle.change },
	})
end

local function completion_row(id: string, key: "dollar" | "separate"): Node
	local label = ui.t(`settings.providers.skills_{key}.label`)
	local value = ui.use_state(prefs.completion(id)[key])
	ui.effect(function()
		value:set(prefs.completion(id)[key])
	end)
	return search.anchor("skills_" .. key, ds.Settings.Row {
		label = label,
		description = ui.t(`settings.providers.skills_{key}.description`),
		control = ds.Switch {
			value = value,
			label = label,
			on_change = function(on: boolean)
				prefs.set_completion(id, key, on)
			end,
		},
	})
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

local function updates_row(id: string): Node
	local policy = ui.use_state("notify")
	ui.effect(function()
		local a = find_agent(id)
		policy:set(if a then (a :: any).update_policy or "notify" else "notify")
	end)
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

type Controls = { native: Toggle, code: Toggle, mcp: Toggle }

local function rows(id: string, nav: add_agent.Nav, controls: Controls): Node
	local keys = ui.computed(function(): { string }
		local a = find_agent(id)
		local list = {}
		if can_rename(id) then
			table.insert(list, "agent_rename")
		end
		if a and a.installed then
			table.insert(list, "native_subagents")
			if controls.code.supported:get() then
				table.insert(list, "code_mode")
			end
			table.insert(list, "zeron_mcp_only")
		end
		table.insert(list, "skills_dollar")
		table.insert(list, "skills_separate")
		if a and a.installed and not own(id) and not cx().on_cloud() then
			table.insert(list, "update_policy")
		end
		if a and (a :: any).registry == true then
			if not agents.runtime_agent(id) then
				table.insert(list, "update")
			end
			table.insert(list, "remove")
		end
		return list
	end)
	local function mcp_description(): string
		local a = find_agent(id)
		local key = if controls.mcp.supported:get() then "description" else "unavailable"
		return ui.t(`settings.providers.zeron_mcp_only.{key}`, { name = if a then a.name else "" }):get()
	end
	return ds.Settings.Each(keys, function(key: string): Node
		if key == "agent_rename" then
			return rename_row(id)
		elseif key == "native_subagents" then
			return toggle_row(key, controls.native)
		elseif key == "code_mode" then
			return toggle_row(key, controls.code)
		elseif key == "zeron_mcp_only" then
			return toggle_row(key, controls.mcp, mcp_description)
		elseif key == "skills_dollar" then
			return completion_row(id, "dollar")
		elseif key == "skills_separate" then
			return completion_row(id, "separate")
		elseif key == "update_policy" then
			return search.anchor(key, updates_row(id))
		elseif key == "remove" then
			return remove_row(id, nav)
		end
		return update_row()
	end, { key = function(key: string): string
		return key
	end })
end

local function settings_page(id: string, nav: add_agent.Nav, controls: Controls): Node
	local first = find_agent(id)
	local fallback = if first then first.name else id
	local selected = tab(id)
	local function available(): string
		if cx().on_cloud() then
			return "cloud"
		end
		return if agents.runtime_agent(id) then "runtime" else "models"
	end
	ui.effect(function()
		local kind = available()
		if kind == "cloud" or (selected:get() == "runtime" and kind ~= "runtime") then
			selected:set("general")
		end
	end)
	local function tab_bar(kind: string): Node
		local options: { any } = { { value = "general", label = ui.t("settings.providers.runtime.general") } }
		if kind == "runtime" then
			table.insert(options, { value = "runtime", label = ui.t("settings.providers.runtime.tab") })
		end
		table.insert(options, { value = "models", label = ui.t("settings.providers.models.tab") })
		return ds.Tabs {
			value = selected,
			label = ui.t("settings.providers.runtime.tabs"),
			inset = ds.Settings.inset(ui.theme.get("space.1") :: number?),
			options = options,
		}
	end
	local function body(kind: string): Node
		if kind == "runtime" then
			return agent_runtime.view(id, cx())
		elseif kind == "models" then
			return search.anchor("models", agent_models.view(id, cx()))
		end
		return rows(id, nav, controls)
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
			ui.show(function()
				return not cx().on_cloud()
			end, ui.presence(available, tab_bar, { w_full = true })),
			ui.presence(function(): string
				return selected:get()
			end, body, search_card.catalog_motion()),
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
	local controls = {
		native = engine_toggle(id, "NativeSubagents", "off"),
		code = engine_toggle(id, "CodeMode", "enabled"),
		mcp = engine_toggle(id, "ZeronMcpOnly", "on"),
	}
	local function body(kind: string): Node
		if kind == "found" then
			return settings_page(id, nav, controls)
		elseif kind == "looking" then
			return ds.ProviderCard.Loading()
		end
		return missing()
	end
	return add_agent.sub_page(
		add_agent.back(ui.t("settings.providers.title"), "agents", nav),
		ui.presence(function(): string
			return availability(id)
		end, body, { w_full = true })
	)
end

return M
