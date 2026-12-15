-- Settings → Providers: the coding agents on this Mac and the accounts they sign in with, the gallery's Providers (demos/example_providers) on the engine's data (

local host = require("@app/screens/settings/host")
local ds = require("@ds")
local agents = require("@account/agents")
local toast = require("@ds/toast")
local search = require("@app/screens/settings/search")
local devices_page = require("@app/screens/settings/devices")
local sessions = require("@account/sessions")
local visits = require("@app/screens/settings/visits")
local registry = require("@account/registry")
local add_agent = require("@app/screens/settings/add_agent")
local agent_settings = require("@app/screens/settings/agent_settings")
local agent_fields = require("@app/screens/settings/agent_fields")
local agent_runtime = require("@app/screens/settings/agent_runtime")
local sign_in_terminal = require("@app/screens/settings/sign_in_terminal")
local cloud = require("@account/cloud")
local usage_fallback = require("@app/screens/settings/usage_fallback")

local M = {}

local function settings_rule(): Node
	if ds.Settings.Rule then
		return ds.Settings.Rule()
	end
	return ui.div {
		class = "settings-rule",
		h = 1,
		w_full = true,
		shrink = 0,
		bg = "$zeron.settings.rule",
		aria_hidden = true,
	}
end

M.ID = "providers"
M.TITLE = "Providers"

local SEARCH_ROWS = {
	{ key = "agents", title = ui.t("settings.providers.agents.label"), terms = ui.t("settings.providers.agents.terms") },
	{
		key = "usage_fallback",
		title = ui.t("settings.providers.usage_fallback.label"),
		terms = ui.t("settings.providers.usage_fallback.terms"),
	},
	{
		key = "native_subagents",
		title = ui.t("settings.providers.native_subagents.label"),
		section = ui.t("settings.providers.agent_settings"),
		terms = ui.t("settings.providers.native_subagents.terms"),
	},
	{
		key = "code_mode",
		title = ui.t("settings.providers.code_mode.label"),
		section = ui.t("settings.providers.agent_settings"),
		terms = ui.t("settings.providers.code_mode.terms"),
	},
	{
		key = "zeron_mcp_only",
		title = ui.t("settings.providers.zeron_mcp_only.label"),
		section = ui.t("settings.providers.agent_settings"),
		terms = ui.t("settings.providers.zeron_mcp_only.terms"),
	},
	{
		key = "update_policy",
		title = ui.t("settings.providers.update_policy.label"),
		section = ui.t("settings.providers.agent_settings"),
		terms = ui.t("settings.providers.update_policy.terms"),
	},
	{
		key = "skills_dollar",
		title = ui.t("settings.providers.skills_dollar.label"),
		section = ui.t("settings.providers.agent_settings"),
		terms = ui.t("settings.providers.skills_dollar.terms"),
	},
	{
		key = "skills_separate",
		title = ui.t("settings.providers.skills_separate.label"),
		section = ui.t("settings.providers.agent_settings"),
		terms = ui.t("settings.providers.skills_separate.terms"),
	},
}
table.insert(SEARCH_ROWS, {
	key = "agent_rename",
	title = ui.t("settings.providers.rename.label"),
	section = ui.t("settings.providers.agent_settings"),
	terms = ui.t("settings.providers.rename.terms"),
})
for _, row in agent_fields.search_rows(ui.t("settings.providers.agent_settings")) do
	table.insert(SEARCH_ROWS, row)
end
table.insert(SEARCH_ROWS, {
	key = "models",
	title = ui.t("settings.providers.models.tab"),
	section = ui.t("settings.providers.agent_settings"),
	terms = ui.t("settings.providers.models.terms"),
})
table.insert(SEARCH_ROWS, { key = "more", title = ui.t("settings.providers.more.label"), terms = ui.t("settings.providers.more.terms") })
table.insert(SEARCH_ROWS, { key = "add_agent", title = ui.t("settings.providers.add.title"), terms = ui.t("settings.providers.add.terms") })
table.insert(SEARCH_ROWS, { key = "add_own", title = ui.t("settings.providers.add.own.title"), terms = ui.t("settings.providers.add.own.terms") })

local function now(): agents.Now
	return agents.now:get() :: agents.Now
end

local function shown(): { agents.Agent }
	local out = {}
	for _, a in now().list do
		if a.mark or (a :: any).registry then
			table.insert(out, a)
		end
	end
	return out
end

local function custom_binary(a: agents.Agent): boolean
	return a.problem == "custom_binary"
end

local CLOUD = "cloud"
local function on_cloud(): boolean
	return now().target == CLOUD
end

local function registry_problem(a: agents.Agent): boolean
	return a.problem == "registry_missing" or a.problem == "registry_no_build"
end

local function binary_set(a: agents.Agent): boolean
	return a.custom_binary == true or custom_binary(a)
end

local function registry_entry(a: agents.Agent): registry.Agent?
	if (a :: any).registry ~= true then
		return nil
	end
	return registry.of_harness(a.id)
end

local function repairable(a: agents.Agent): boolean
	if on_cloud() then
		return false
	end
	local entry = registry_entry(a)
	if a.problem ~= "registry_missing" or entry == nil then
		return false
	end
	return entry.added ~= nil and not entry.delisted and entry.own ~= true and entry.readiness ~= "no-build"
end

local function listed(a: agents.Agent): boolean
	return a.installed or custom_binary(a) or registry_problem(a)
end

local function installed(): { agents.Agent }
	local out = {}
	for _, a in shown() do
		if listed(a) then
			table.insert(out, a)
		end
	end
	return out
end

local function missing(): { agents.Agent }
	local out = {}
	for _, a in shown() do
		if not listed(a) then
			table.insert(out, a)
		end
	end
	return out
end

local function computers(): { sessions.Device }
	return sessions.computers(sessions.devices:get(), true)
end
local function here(): string?
	for _, d in sessions.now:peek().devices or {} do
		if d.here then
			return d.id
		end
	end
	return nil
end
local SEARCH_AGENTS: { [string]: { string } } = {
	native_subagents = { "claude-code" },
	code_mode = { "codex", "muse" },
	update_policy = {},
	skills_dollar = {},
	skills_separate = {},
}

local ZERON_MCP_ONLY = { "claude-code", "codex", "pi" }

local function runtime_ids(list: { agents.Agent }, field: string): { string }
	local out = {}
	for _, a in list do
		if table.find(agents.runtime_fields(a.id), field) then
			table.insert(out, a.id)
		end
	end
	return out
end

local search_skips = ui.computed(function(): string
	local out = {}
	if on_cloud() then
		table.insert(out, "usage_fallback")
	end
	if now().state ~= "looking" then
		local renameable = false
		for _, a in shown() do
			if string.sub(a.id, 1, 8) == "acp.own." and a.can_rename == true then
				renameable = true
				break
			end
		end
		if on_cloud() or not renameable then
			table.insert(out, "agent_rename")
		end
		for _, f in agent_fields.LIST do
			if on_cloud() or #runtime_ids(shown(), f.name) == 0 then
				table.insert(out, f.key)
			end
		end
	end
	return table.concat(out, ",")
end)
ui.effect(function()
	local skips = string.split(search_skips:get(), ",")
	local rows = {}
	for _, row in SEARCH_ROWS do
		if not table.find(skips, row.key) then
			table.insert(rows, row)
		end
	end
	search.index(M.ID, ui.t("settings.providers.title"), ui.t("settings.providers.terms"), rows)
end)

local function runtime_search(key: string?): boolean
	return agent_fields.keyed(key) ~= nil
end

local function search_agent(key: string): string?
	if key == "models" then
		local first = installed()[1]
		return if first and not on_cloud() then first.id else nil
	end
	if runtime_search(key) and on_cloud() then
		return nil
	end
	local list = installed()
	if key == "agent_rename" then
		if on_cloud() then
			return nil
		end
		for _, a in shown() do
			if string.sub(a.id, 1, 8) == "acp.own." and a.can_rename == true then
				return a.id
			end
		end
		return nil
	end
	local preferred = SEARCH_AGENTS[key]
	local field = agent_fields.keyed(key)
	if key == "zeron_mcp_only" then
		preferred = {}
		for _, a in list do
			if table.find(ZERON_MCP_ONLY, a.id) then
				table.insert(preferred, a.id)
			end
		end
	elseif field then
		preferred = runtime_ids(list, field.name)
		if #preferred == 0 then
			list = shown()
			preferred = runtime_ids(list, field.name)
		end
		if #preferred == 0 then
			return nil
		end
	end
	if not preferred or (key == "update_policy" and on_cloud()) then
		return nil
	end
	if #preferred == 0 then
		for _, a in list do
			if key ~= "update_policy" or string.sub(a.id, 1, 8) ~= "acp.own." then
				return a.id
			end
		end
		return nil
	end
	for _, id in preferred do
		for _, a in list do
			if a.id == id then
				return id
			end
		end
	end
	return nil
end

local function search_tab(key: string): string?
	if runtime_search(key) then
		return "runtime"
	elseif key == "models" then
		return "models"
	end
	return nil
end

local function cloud_choice(): { any }
	if cloud.on() or on_cloud() then
		return { { value = CLOUD, label = ui.t("settings.providers.cloud"):get(), icon = "cloud" } }
	end
	return {}
end
local function shown_device(): string?
	return now().target or here()
end
local function device_name(): string
	local id = shown_device()
	if id == CLOUD then
		return ui.t("settings.providers.cloud"):get()
	end
	for _, d in computers() do
		if d.id == id then
			return if d.here then ui.t("settings.providers.this_mac"):get() else d.name
		end
	end
	return ui.t("settings.providers.this_mac"):get()
end
local function remote_name(): string
	local id = now().target
	for _, d in computers() do
		if d.id == id then
			return d.name
		end
	end
	return ui.t("settings.providers.that_device"):get()
end
local function choose_device(id: string)
	search.opened:set(nil)
	agents.target(if id == here() then nil else id)
	if id ~= CLOUD then
		registry.load()
	end
end

local view = ui.state("settings_providers_view", "agents")
local function go(v: string, open_tab: string?)
	local id = string.match(v, "^agent:(.+)$")
	if id then
		add_agent.visit(id)
	end
	local settings_id = string.match(v, "^settings:(.+)$")
	if settings_id then
		agent_settings.visit(settings_id, open_tab)
	end
	view:set(v)
	if v ~= "agents" then
		registry.load()
	end
end
local nav = { go = go, device = device_name }

local function by_id(a: agents.Agent): string
	return a.id
end

local function kind(): string
	local s = now().state
	if s == "looking" or s == "unavailable" then
		return s
	end
	return if now().target == "cloud" then "cloud" else "found"
end

local function engine_params(params: { [string]: any }): { [string]: any }
	local target = now().target
	if target then
		params.targetDeviceId = target
	end
	return params
end

agent_settings.setup {
	shown_device = shown_device,
	device_name = device_name,
	on_cloud = on_cloud,
	engine_params = engine_params,
	remote = function(): boolean
		return now().target ~= nil and now().target ~= CLOUD
	end,
	picker = function(): Node
		return devices_page.picker(shown_device, choose_device, cloud_choice)
	end,
	current = function(id: string): boolean
		return view:peek() == `settings:{id}`
	end,
}

local reset_open = ui.state("settings_reset_open", false)
local reset_for = ui.state("settings_reset_for", "")
local reset_choice = ui.state("settings_reset_choice", "")

local function reset_account(): agents.Account?
	local id = reset_for:get()
	if id == "" then
		return nil
	end
	for _, a in now().list do
		for _, acc in a.accounts do
			if acc.id == id then
				return acc
			end
		end
	end
	return nil
end

local function open_resets(account: string?)
	if account then
		reset_for:set(account)
		reset_open:set(true)
	end
end

local function resets_dialog(): Node
	ui.effect(function()
		if reset_open:get() and reset_account() == nil then
			reset_open:set(false)
		end
	end)
	return ds.ProviderCard.ResetsDialog {
		open = reset_open,
		account = reset_account :: any,
		choice = reset_choice,
		on_use = function(acc, credit: string)
			if acc.id then
				agents.use_reset(acc.id, credit)
			end
		end,
	}
end

local function card(row: State<agents.Agent>): Node
	local first = row:peek()
	local id = first.id
	local from_registry = (first :: any).registry == true
	local cloud_card = on_cloud()
	local on = ui.use_state(first.enabled)
	local engine_said = first.enabled
	ui.effect(function()
		local said, flipped = row:get().enabled, on:get()
		if said ~= engine_said then
			engine_said = said
			if flipped ~= said then
				on:set(said)
			end
		elseif flipped ~= said and not cloud_card then
			local answer = agents.set_enabled(id, flipped)
			if answer then
				answer:after(function() end, function()
					if on:peek() == flipped and row:peek().enabled == said then
						on:set(said)
					end
				end)
			end
		end
	end)
	return ds.ProviderCard.Card {
		provider = { id = id, name = first.name, mark = first.mark, icon = (first :: any).icon },
		version = function()
			return row:get().version
		end,
		latest = function()
			return (row:get() :: any).latest
		end,
		updating = function()
			return (row:get() :: any).updating == true
		end,
		sign_in_only = from_registry,
		fixed = cloud_card,
		login_note = function(): string?
			return (row:get() :: any).login_note
		end,
		terminal = function(): boolean
			return (row:get() :: any).login_command ~= nil
		end,
		login_page = function(): boolean
			return (row:get() :: any).login_page ~= nil
		end,
		on_open_page = function()
			agents.open_page(id)
		end,
		login_code = function(): string?
			return (row:get() :: any).login_code
		end,
		signed_in = function(): boolean?
			return (row:get() :: any).signed_in
		end,
		signed_in_as = function(): string?
			return (row:get() :: any).signed_in_as
		end,
		can_sign_out = function(): boolean
			return (row:get() :: any).can_sign_out == true
		end,
		signing_out = function(): boolean
			return (row:get() :: any).signing_out == true
		end,
		on_sign_out = function()
			agents.sign_out(id)
		end,
		login_methods = function()
			return (row:get() :: any).login_methods or {}
		end,
		on_sign_in_with = function(method: string)
			agents.sign_in_with(id, method)
		end,
		on_key = function(var: string, value: string)
			agents.set_key(id, var, value, function()
				agent_runtime.reload(id)
			end)
		end,
		on_terminal = function()
			local command = (row:peek() :: any).login_command
			if command then
				sign_in_terminal.show {
					id = id,
					name = first.name,
					command = command,
					device = now().target,
					device_name = device_name(),
				}
			end
		end,
		on_update = function()
			host.call("agents.update", id):after(function() end, function(err: any)
				toast.show {
					title = ui.t("settings.providers.couldnt_update", { name = first.name }):get(),
					body = if err.message == "offline"
						then ui.t("settings.providers.cant_reach", { device = device_name() }):get()
						else ui.t("settings.providers.try_later"):get(),
					tone = "danger",
				}
			end)
		end,
		accounts = function()
			return row:get().accounts :: any
		end,
		foot = function()
			return row:get().login
		end,
		enabled = on,
		active = function()
			for _, acc in row:get().accounts do
				if acc.active then
					return acc.email
				end
			end
			return nil
		end,
		settings = true,
		on_settings = function()
			go("settings:" .. id)
		end,
		on_add = function()
			agents.sign_in(id)
		end,
		can_add = function(): boolean
			return (row:get() :: any).can_add ~= false
		end,
		note = function(): string?
			return (row:get() :: any).cloud_note
		end,
		problem = function(): string?
			local a = row:get()
			if custom_binary(a) then
				return ui.t("settings.providers.custom_binary.message"):get()
			elseif a.problem == "registry_missing" then
				return ui.t("settings.providers.problem.registry_missing.message"):get()
			elseif a.problem == "registry_no_build" then
				return ui.t("settings.providers.problem.registry_no_build.message"):get()
			end
			return nil
		end,
		problem_locks_switch = function(): boolean
			local a = row:get()
			return a.problem ~= "registry_no_build" or not a.installed
		end,
		problem_action = function(): string?
			local a = row:get()
			if custom_binary(a) then
				return ui.t("settings.providers.custom_binary.action"):get()
			elseif repairable(a) then
				return ui.t("settings.providers.problem.registry_missing.action"):get()
			end
			return nil
		end,
		on_problem_action = function()
			local a = row:get()
			if custom_binary(a) then
				go("settings:" .. id, "runtime")
			elseif repairable(a) then
				local entry = registry_entry(a)
				if entry then
					registry.add(entry.id):after(function() end, function(err: any)
						local message = if type(err) == "table" then err.message else tostring(err)
						toast.show {
							title = ui.t("settings.providers.problem.registry_missing.failed", { name = a.name }),
							body = message,
							tone = "danger",
						}
					end)
				end
			end
		end,
		groups = if first.groups
			then function()
				return (row:get().groups or {}) :: any
			end
			else nil,
		login_for = function(): string?
			return row:get().login_for
		end,
		on_add_to = function(provider: string)
			agents.sign_in_to(id, provider)
		end,
		on_add_key = function(provider: string, key: string, name: string?, base_url: string?): any
			return agents.add_key(id, provider, key, name, base_url)
		end,
		on_rename = function(acc, name: string): any
			return agents.rename(id, acc.id, name)
		end,
		keys_kept = function(): string?
			if on_cloud() then
				return ui.t("settings.providers.cloud_key_kept"):get()
			elseif now().target then
				return ui.t("settings.providers.remote_key_kept", { device = remote_name(), agent = first.name }):get()
			end
			return nil
		end,
		key_request = function(): string?
			local agent, provider = string.match(agents.key_request:get(), "^([^:]+):(.+)$")
			return if agent == id then provider else nil
		end,
		key_request_seen = function()
			agents.key_request:set("")
		end,
		on_code = function(code: string)
			agents.complete(id, code)
		end,
		settle = function(next: string)
			local login = row:peek().login
			if next == "waiting" then
				agents.retry(row:peek())
			elseif login == "waiting" or login == "code" then
				agents.cancel(id)
			else
				agents.dismiss(id)
			end
		end,
		on_switch = function(acc)
			if acc.id then
				agents.switch(id, acc.id):after(function() end, function(err: any)
					local message = if type(err) == "table" then err.message else nil
					toast.show {
						title = ui.t("settings.providers.couldnt_switch"):get(),
						body = if message == "offline"
							then ui.t("settings.providers.cant_reach", { device = device_name() }):get()
							else message,
						tone = "danger",
					}
				end)
			end
		end,
		on_remove = function(acc)
			if acc.id then
				agents.remove(id, acc.id)
			end
		end,
		on_reset = function(acc)
			open_resets(acc.id)
		end,
		on_dismiss_reset = function(acc)
			if acc.id then
				agents.dismiss_reset(acc.id)
			end
		end,
	}
end

local function cards(): Node
	return search.anchor(
		"agents",
		ui.column {
			w_full = true,
			gap = "$space.4",
			ui.each(ui.computed(installed), function(_a: agents.Agent, _i: number, row: State<agents.Agent>): Node
				return card(row)
			end, {
				key = function(a: agents.Agent): string
					return `{now().target or ""}|{a.id}`
				end,
			}),
		}
	)
end

local function more(): Node
	local list = ui.computed(missing)
	local function top(): string?
		local l = list:get()
		return if l[1] then l[1].id else nil
	end
	local function others(): number
		local n = 0
		for _, a in registry.now:get().agents do
			if not a.built_in and not a.delisted and not a.added then
				n += 1
			end
		end
		return n
	end
	return search.anchor(
		"more",
		ds.Settings.Section {
			title = ui.t("settings.providers.more.label"),
			description = ui.t("settings.providers.more.description"),
			ds.Settings.Group {
				ui.column {
					w_full = true,
					ui.each(list, function(_a: agents.Agent, _i: number, row: State<agents.Agent>): Node
						local a = row:peek()
						return ui.column {
							w_full = true,
							ui.show(function()
								return top() ~= a.id
							end, settings_rule()),
							ds.ProviderCard.InstallRow({
								id = a.id,
								name = a.name,
								mark = a.mark,
								icon = a.icon,
								manual = not a.can_install or binary_set(a),
								action = ui.show(function()
									return not on_cloud() and table.find(agents.runtime_fields(a.id), "binary") ~= nil
								end, function(): Node
									return ds.Button {
										ui.t("settings.providers.choose_binary"),
										tone = "ghost",
										size = "sm",
										on_click = function()
											go(`settings:{a.id}`, "runtime")
										end,
									}
								end),
							}, function()
								return row:get().installing
							end, function()
								agents.install(a.id)
							end),
						}
					end, { key = by_id }),
					ui.show(function()
						return #list:get() > 0
					end, settings_rule()),
					ds.Settings.Row {
						label = ui.t("settings.providers.add.row_label"),
						description = function(): string
							local n = others()
							return if n > 0
								then ui.t("settings.providers.add.row_description", { n = n }):get()
								else ui.t("settings.providers.add.row_description_none"):get()
						end,
						lead = ds.ProviderCard.disc(ds.Icon { name = "plus", size = 16 }),
						on_click = function()
							go("add")
						end,
					},
				},
			},
		}
	)
end

local function body(k: string): Node
	if k == "looking" then
		return ds.ProviderCard.Loading()
	elseif k == "unavailable" then
		return ds.ProviderCard.Unavailable(function()
			return device_name()
		end, agents.load)
	end
	if k == "cloud" then
		return ui.column { w_full = true, gap = "$space.6", cards() }
	end
	return ui.column {
		w_full = true,
		gap = "$space.6",
		cards(),
		usage_fallback.view {
			shown_device = shown_device,
			device_name = device_name,
			engine_params = engine_params,
			agents = installed,
		},
		more(),
	}
end

local function agents_page(): Node
	return ds.Settings.Page {
		title = ui.t("settings.providers.title"),
		description = ui.t("settings.providers.description"),
		trail = devices_page.picker(shown_device, choose_device, cloud_choice),
		trail_top = true,
		ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" }),
	}
end

local function page_for(v: string): Node
	if v == "add" then
		return add_agent.registry_page(nav)
	elseif v == "own" then
		return add_agent.own_page(nav)
	end
	local id = string.match(v, "^agent:(.+)$")
	if id then
		return add_agent.agent_page(id, nav)
	end
	local settings_id = string.match(v, "^settings:(.+)$")
	if settings_id then
		return agent_settings.page(settings_id, nav)
	end
	return agents_page()
end

function M.view(): Node
	ui.on_cleanup(function()
		search.opened:set(nil)
	end)
	visits.once("providers", function()
		if cloud.now:peek().phase == "unknown" then
			cloud.load()
		end
		agents.load()
		registry.load()
		if view:peek() ~= "agents" then
			view:set("agents")
		end
	end)
	ui.effect(function()
		local opened = search.opened:get()
		if opened == nil then
			return
		end
		if opened.page == M.ID and (opened.key == "add_agent" or opened.key == "add_own") then
			search.opened:set(nil)
			if not on_cloud() then
				go(if opened.key == "add_agent" then "add" else "own")
			end
			return
		end
		local id: string? = nil
		if opened.page == M.ID and opened.key then
			id = search_agent(opened.key)
		end
		if id then
			search.opened:set(nil)
			go("settings:" .. id, search_tab(opened.key))
		elseif now().state ~= "looking" then
			search.opened:set(nil)
		end
	end)
	return ui.column {
		w_full = true,
		items = "center",
		ui.presence(function(): string
			return view:get()
		end, function(v: string): Node
			return ui.column { w_full = true, items = "center", page_for(v) }
		end, { w_full = true, enter = { opacity = { 0, 1 }, y = { 6, 0 }, duration = 160 }, exit = { opacity = 0, duration = 80 }, mode = "wait" }),
		resets_dialog(),
		sign_in_terminal.Dialog(function(id: string)
			agents.dismiss(id)
			agents.load()
		end),
	}
end

return M
