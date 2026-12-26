local PAGE = "#settings-page"
local NAV = "#settings-nav"
local FIELD = `{NAV} >> role:textbox "Search settings"`

local function open(with_cloud: boolean?): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	if with_cloud then
		app:command("cloud_stub.offer")
	end
	app:command("shell.settings")
	app:frames(20)
	return app
end

local function providers(app: any)
	app:click(`{NAV} >> role:tab "Providers"`)
	app:frames(30)
end

local function choose(app: any, query: string)
	app:fill(FIELD, query)
	app:frames(10)
	app:key("Enter")
	app:frames(30)
end

local function page(app: any): string
	return app:tree(PAGE)
end

test("settings search opens an agent's row from another settings page", function()
	local app = open()
	app:click(`{NAV} >> role:tab "General"`)
	app:frames(20)
	choose(app, "native subagents")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> #setting-native_subagents`)).to_be(true)
end)

test("settings search opens an agent's row from the Providers list", function()
	local app = open()
	providers(app)
	choose(app, "update policy")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> #setting-update_policy`)).to_be(true)
end)

test("settings search moves from one agent's page to the right one", function()
	local app = open(true)
	providers(app)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "Cloud"')
	app:frames(30)
	app:click(`{PAGE} >> role:button "Codex settings"`)
	app:frames(30)
	expect(page(app)).to_contain('heading "Codex"')
	choose(app, "native subagents")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> #setting-native_subagents`)).to_be(true)
end)

test("settings search stays on Providers with no suitable agent", function()
	local app = open()
	providers(app)
	choose(app, "code mode")
	expect(page(app)).to_contain('heading "Providers"')
	expect(app:has(`{PAGE} >> #setting-code_mode`)).to_be(false)
end)

test("settings search scrolls to the row and lights it", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "looking", list = {} })
	app:frames(5)
	app:resize(760, 520)
	app:frames(10)
	app:fill(FIELD, "code mode")
	app:frames(10)
	app:key("Enter")
	app:frames(40)
	app:set_state("agents", {
		state = "ready",
		list = {
			{
				id = "codex",
				name = "Codex",
				mark = "openai",
				installed = true,
				can_install = true,
				enabled = true,
				version = "1.0.0",
				installing = false,
				login = "idle",
				accounts = {},
			},
		},
	})
	app:frames(76)
	expect(page(app)).to_contain('heading "Codex"')
	expect(app:has(`{PAGE} >> #setting-code_mode`)).to_be(true)
	expect(app:state("shell_settings_scroll") > 0).to_be(true)
	expect(app:state("settings_search_lit")).to_be("code_mode")
end)

test("settings search waits past its highlight for a slow agents list", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "looking", list = {} })
	app:frames(5)
	app:fill(FIELD, "binary path")
	app:frames(10)
	app:key("Enter")
	app:frames(120)
	expect(app:state("settings_search_lit")).to_be(nil)
	app:set_state("agents", {
		state = "ready",
		list = {
			{
				id = "codex",
				name = "Codex",
				mark = "openai",
				installed = true,
				can_install = true,
				enabled = true,
				version = "1.0.0",
				installing = false,
				login = "idle",
				accounts = {},
			},
		},
	})
	app:frames(30)
	expect(page(app)).to_contain('heading "Codex"')
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(true)
end)

test("settings search clearing the field cancels a pending open", function()
	local app = open()
	providers(app)
	local before = app:state("agents")
	app:set_state("agents", { state = "looking", list = {} })
	app:frames(5)
	choose(app, "binary path")
	expect(app:state("settings_search_opened")).never.to_be(nil)
	app:fill(FIELD, "")
	app:frames(10)
	expect(app:state("settings_search_opened")).to_be(nil)
	app:set_state("agents", before)
	app:frames(30)
	expect(page(app)).to_contain('heading "Providers"')
end)

test("settings search leaving Providers cancels a pending open", function()
	local app = open()
	providers(app)
	local before = app:state("agents")
	app:set_state("agents", { state = "looking", list = {} })
	app:set_state("settings_search_opened", { page = "providers", key = "binary_path", n = 1 })
	app:frames(5)
	expect(app:state("settings_search_opened")).never.to_be(nil)
	app:click(`{NAV} >> role:tab "General"`)
	app:frames(30)
	expect(app:state("settings_search_opened")).to_be(nil)
	app:set_state("agents", before)
	app:frames(20)
	app:click(`{NAV} >> role:tab "Providers"`)
	app:frames(30)
	expect(page(app)).to_contain('heading "Providers"')
end)

test("settings search changing the device cancels a pending open", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "looking", list = {} })
	app:frames(5)
	choose(app, "binary path")
	expect(app:state("settings_search_opened")).never.to_be(nil)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "devbox"')
	app:frames(30)
	expect(app:state("settings_search_opened")).to_be(nil)
	expect(page(app)).to_contain('heading "Providers"')
end)

test("settings search follows the same result clicked again", function()
	local app = open()
	providers(app)
	app:fill(FIELD, "binary path")
	app:frames(10)
	app:click(`#settings-search-results >> role:option "Binary path"`)
	app:frames(20)
	expect(page(app)).to_contain('heading "Claude Code"')
	app:scroll(PAGE, -2000)
	app:click(`{PAGE} >> role:button "Back to Providers"`)
	app:frames(10)
	expect(page(app)).to_contain('heading "Providers"')
	app:fill(FIELD, "binary path")
	app:frames(10)
	app:click(`#settings-search-results >> role:option "Binary path"`)
	app:frames(20)
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(true)
end)

test("settings search opens the runtime rows", function()
	local app = open()
	providers(app)
	choose(app, "binary path")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("binary_path")
	choose(app, "flags")
	expect(app:has(`{PAGE} >> role:textbox "Launch arguments"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-launch_args`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("launch_args")
	choose(app, "api key")
	expect(app:has(`{PAGE} >> role:textbox "Launch arguments"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-env_vars`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("env_vars")
end)

test("settings search opens Claude's auto-compact window row", function()
	local app = open()
	providers(app)
	choose(app, "autocompact")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> role:textbox "Auto-compact window"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-auto_compact_window`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("auto_compact_window")
end)

test("settings search prefers an installed agent for runtime rows", function()
	local app = open()
	providers(app)
	app:set_state("agents", {
		state = "ready",
		list = {
			{
				id = "claude-code",
				name = "Claude Code",
				mark = "claude",
				installed = false,
				can_install = true,
				enabled = false,
				version = nil,
				installing = false,
				login = "idle",
				accounts = {},
			},
			{
				id = "codex",
				name = "Codex",
				mark = "openai",
				installed = true,
				can_install = true,
				enabled = true,
				version = "1.0.0",
				installing = false,
				login = "idle",
				accounts = {},
			},
		},
	})
	app:frames(20)
	choose(app, "binary path")
	expect(page(app)).to_contain('heading "Codex"')
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("binary_path")
end)

test("settings search runtime entries do not open on Cloud", function()
	local app = open(true)
	providers(app)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "Cloud"')
	app:frames(30)
	choose(app, "binary path")
	expect(page(app)).to_contain('heading "Providers"')
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(false)
end)

test("settings search follows a lit row once while agents publish", function()
	local app = open()
	providers(app)
	choose(app, "binary path")
	expect(page(app)).to_contain('heading "Claude Code"')
	app:scroll(PAGE, -2000)
	app:click(`{PAGE} >> role:button "Back to Providers"`)
	app:frames(20)
	expect(page(app)).to_contain('heading "Providers"')
	app:command("settings_stub.custom_binary")
	app:frames(20)
	expect(page(app)).to_contain('heading "Providers"')
	expect(page(app)).never.to_contain('heading "Claude Code"')
end)

test("settings search opens an agent's Models tab", function()
	local app = open()
	providers(app)
	choose(app, "opus")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> #setting-models`)).to_be(true)
	expect(app:has(`{PAGE} >> role:switch "Show Opus in the model picker"`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("models")
end)

test("settings search opens runtime settings for an uninstalled agent", function()
	local app = open()
	providers(app)
	app:command("settings_stub.missing_binary")
	app:frames(20)
	choose(app, "binary path")
	expect(page(app)).to_contain('heading "Claude Code"')
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("binary_path")
end)

local function listed(id: string, name: string, mark: string, fields: { string }?): any
	return {
		id = id,
		name = name,
		mark = mark,
		installed = true,
		can_install = true,
		enabled = true,
		version = "1.0.0",
		installing = false,
		login = "idle",
		accounts = {},
		fields = fields,
	}
end

test("settings search for binary opens an agent that has it", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "ready", list = { listed("cursor", "Cursor", "cursor", {}), listed("fx", "Fx", "fx", { "binary", "env" }) } })
	app:frames(20)
	choose(app, "binary path")
	expect(page(app)).to_contain('heading "Fx"')
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> #setting-binary_path`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("binary_path")
end)

test("settings search for arguments skips agents without them", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "ready", list = { listed("cursor", "Cursor", "cursor", {}), listed("fx", "Fx", "fx", { "binary", "env" }) } })
	app:frames(20)
	choose(app, "flags")
	expect(page(app)).to_contain('heading "Providers"')
	expect(app:has(`{PAGE} >> #setting-launch_args`)).to_be(false)
end)

local function launch_asks(app: any): number
	local n = 0
	for _, c in (app:state("settings_stub_calls") :: any) or {} do
		n += if string.find(c, "GetAgentLaunch", 1, true) then 1 else 0
	end
	return n
end

test("settings search routes runtime rows without asking any engine for launch settings", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "ready", list = { listed("cursor", "Cursor", "cursor", {}), listed("fx", "Fx", "fx", { "binary", "env" }) } })
	app:frames(20)
	expect(launch_asks(app)).to_be(0)
	choose(app, "flags")
	expect(page(app)).to_contain('heading "Providers"')
	expect(launch_asks(app)).to_be(0)
	choose(app, "api key")
	expect(page(app)).to_contain('heading "Fx"')
	expect(app:state("settings_search_lit")).to_be("env_vars")
end)

test("settings search for variables and binary opens a registry agent's rows", function()
	local app = open()
	providers(app)
	local gemini = listed("acp.gemini", "Gemini CLI", nil :: any, { "binary", "env" })
	gemini.registry = true
	app:set_state("agents", { state = "ready", list = { listed("cursor", "Cursor", "cursor", {}), gemini } })
	app:frames(20)
	choose(app, "variables")
	expect(page(app)).to_contain('heading "Gemini CLI"')
	expect(app:has(`{PAGE} >> role:button "Add variable"`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("env_vars")
	choose(app, "binary")
	expect(page(app)).to_contain('heading "Gemini CLI"')
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:state("settings_search_lit")).to_be("binary_path")
end)

test("settings search opens the Add an agent and Run your own agent pages", function()
	local app = open()
	providers(app)
	choose(app, "add an agent")
	expect(page(app)).to_contain('heading "Add an agent"')
	choose(app, "run your own agent")
	expect(page(app)).to_contain('heading "Run your own agent"')
end)

local function offered(app: any, query: string, title: string): boolean
	app:fill(FIELD, query)
	app:frames(10)
	return app:has(`#settings-search-results >> role:option "{title}"`)
end

test("settings search lists a runtime row only when an agent on the device has it", function()
	local app = open()
	providers(app)
	app:set_state("agents", { state = "ready", list = { listed("fx", "Fx", "fx", { "binary", "env" }) } })
	app:frames(20)
	expect(offered(app, "sign-in method", "Sign-in method")).to_be(false)
	expect(offered(app, "binary path", "Binary path")).to_be(true)
	local gemini = listed("acp.gemini", "Gemini CLI", nil :: any, { "binary", "env", "sign_in_method" })
	gemini.registry = true
	app:set_state("agents", { state = "ready", list = { listed("fx", "Fx", "fx", { "binary", "env" }), gemini } })
	app:frames(20)
	expect(offered(app, "sign-in method", "Sign-in method")).to_be(true)
end)

test("settings search lists no runtime rows on Cloud", function()
	local app = open(true)
	providers(app)
	expect(offered(app, "binary path", "Binary path")).to_be(true)
	app:fill(FIELD, "")
	app:frames(10)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "Cloud"')
	app:frames(30)
	expect(offered(app, "binary path", "Binary path")).to_be(false)
	expect(offered(app, "config directory", "Config directory")).to_be(false)
end)
