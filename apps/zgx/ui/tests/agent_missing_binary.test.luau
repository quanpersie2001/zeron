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
	expect(shows(app, PAGE, "Native subagents")).to_be(true)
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
