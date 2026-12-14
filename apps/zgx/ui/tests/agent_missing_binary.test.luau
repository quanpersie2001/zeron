local PAGE = "#settings-page"
local NAV = "#settings-nav"
local MESSAGE = "Its custom binary is missing or can't be run."

local function settle(app: any)
	app:frames(30)
end

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "Providers"`)
	settle(app)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function name_rows(app: any): number
	local _, n = app:tree(PAGE):gsub('text "Claude Code"', "")
	return n
end

local function calls(app: any): { string }
	return (app:state("settings_stub_calls") :: any) or {}
end

local function asked(app: any, entry: string): boolean
	for _, c in calls(app) do
		if c == entry then
			return true
		end
	end
	return false
end

test("a custom binary problem keeps the agent as a card, out of More agents", function()
	local app = open()
	app:command("settings_stub.custom_binary")
	settle(app)
	expect(shows(app, PAGE, MESSAGE)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Runtime settings"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Claude Code settings"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Update"`)).to_be(false)
	expect(shows(app, PAGE, "More agents")).to_be(true)
	expect(name_rows(app)).to_be(1)
	expect(app:error()).to_be_nil()
end)

test("a custom binary problem's runtime settings action opens the Runtime tab", function()
	local app = open()
	app:command("settings_stub.custom_binary")
	settle(app)
	app:click(`{PAGE} >> role:button "Runtime settings"`)
	settle(app)
	expect(app:has(`{PAGE} >> role:heading "Claude Code"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Launch arguments"`)).to_be(true)
	app:click(`{PAGE} >> "Providers"`)
	settle(app)
	app:click(`{PAGE} >> role:button "Claude Code settings"`)
	settle(app)
	expect(app:has(`{PAGE} >> role:heading "Claude Code"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(false)
	expect(shows(app, PAGE, "Native subagents")).to_be(false)
	expect(shows(app, PAGE, "Use $ for skills")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("without the custom binary problem nothing changes", function()
	local app = open()
	app:command("settings_stub.empty_problem")
	settle(app)
	expect(shows(app, PAGE, MESSAGE)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Runtime settings"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Connect a Claude Code account"`)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a record with no custom binary problem field behaves as today", function()
	local app = open()
	app:command("settings_stub.no_problem_field")
	settle(app)
	expect(shows(app, PAGE, MESSAGE)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Runtime settings"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Connect a Claude Code account"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("an uninstalled runtime agent offers choosing an existing binary", function()
	local app = open()
	app:command("settings_stub.missing_binary")
	settle(app)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(true)
	app:click(`{PAGE} >> role:button "Choose an existing binary"`)
	settle(app)
	expect(app:has(`{PAGE} >> role:heading "Claude Code"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Launch arguments"`)).to_be(true)
	app:click(`{PAGE} >> role:tab "General"`)
	settle(app)
	expect(shows(app, PAGE, "Native subagents")).to_be(false)
	expect(shows(app, PAGE, "Only Zeron's MCP servers")).to_be(false)
	expect(shows(app, PAGE, "Updates")).to_be(false)
	expect(shows(app, PAGE, "Use $ for skills")).to_be(true)
	expect(app:error()).to_be_nil()
end)

local function missing_agent(id: string, name: string, fields: { string }): any
	return {
		id = id,
		name = name,
		mark = id,
		installed = false,
		can_install = true,
		enabled = false,
		installing = false,
		login = "idle",
		accounts = {},
		fields = fields,
	}
end

local function launch_asks(app: any): number
	local n = 0
	for _, c in calls(app) do
		n += if string.find(c, "GetAgentLaunch", 1, true) then 1 else 0
	end
	return n
end

test("an uninstalled agent offers choosing a binary only when its descriptor has one, without asking the engine", function()
	local app = open()
	app:set_state("agents", { state = "ready", list = { missing_agent("cursor", "Cursor", {}), missing_agent("fx", "Fx", { "binary", "env" }) } })
	settle(app)
	expect(shows(app, PAGE, "Cursor")).to_be(true)
	local _, choices = app:tree(PAGE):gsub('button "Choose an existing binary"', "")
	expect(choices).to_be(1)
	expect(launch_asks(app)).to_be(0)
	app:click(`{PAGE} >> role:button "Choose an existing binary"`)
	settle(app)
	expect(app:has(`{PAGE} >> role:heading "Fx"`)).to_be(true)
	expect(asked(app, "settings.engine:GetAgentLaunch:fx:here")).to_be(true)
end)


test("a custom binary in More agents hides the install action", function()
	local app = open()
	local fx = missing_agent("fx", "Fx", { "binary", "env" })
	fx.custom_binary = true
	app:set_state("agents", { state = "ready", list = { fx } })
	settle(app)
	expect(shows(app, PAGE, "Fx")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Choose an existing binary"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("saving a missing agent's binary puts it in Your agents", function()
	local app = open()
	app:command("settings_stub.missing_binary")
	settle(app)
	app:click(`{PAGE} >> role:button "Choose an existing binary"`)
	settle(app)
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/private/claude")
	app:key("Enter")
	settle(app)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:binary:/private/claude:here")).to_be(true)
	app:command("settings_stub.binary_found")
	settle(app)
	app:click(`{PAGE} >> "Providers"`)
	settle(app)
	expect(app:has(`{PAGE} >> role:button "Claude Code settings"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("a troubled agent that is off cannot be switched on", function()
	local app = open()
	app:command("settings_stub.custom_binary")
	settle(app)
	local switch = `{PAGE} >> role:switch "Claude Code on"`
	expect(app:tree(switch)).to_contain("disabled")
	app:click(switch)
	settle(app)
	expect(asked(app, "agents.set_enabled:claude-code:true")).to_be(false)
	expect(app:tree(switch)).to_contain("unchecked")
	expect(app:error()).to_be_nil()
end)

test("a troubled agent that is on can still be switched off", function()
	local app = open()
	app:command("settings_stub.custom_binary_on")
	settle(app)
	local switch = `{PAGE} >> role:switch "Claude Code on"`
	expect(app:tree(switch)).never.to_contain("disabled")
	app:click(switch)
	settle(app)
	expect(asked(app, "agents.set_enabled:claude-code:false")).to_be(true)
	expect(app:tree(switch)).to_contain("unchecked")
	expect(app:error()).to_be_nil()
end)

test("a refused enable puts the switch back", function()
	local app = open()
	app:command("settings_stub.agent_off")
	settle(app)
	app:command("settings_stub.refuse_next")
	local switch = `{PAGE} >> role:switch "Claude Code on"`
	app:click(switch)
	settle(app)
	expect(asked(app, "agents.set_enabled:claude-code:true")).to_be(true)
	expect(app:tree(switch)).to_contain("unchecked")
	expect(app:error()).to_be_nil()
end)
