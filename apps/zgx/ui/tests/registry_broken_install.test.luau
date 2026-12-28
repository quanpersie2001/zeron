local PAGE = "#settings-page"
local NAV = "#settings-nav"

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

local function shows(app: any, text: string): boolean
	return app:tree(PAGE):find(text, 1, true) ~= nil
end

local function calls(app: any): string
	local list = (app:state("registry_stub_calls") :: any) or {}
	return table.concat(list, ",")
end

local function registry_row(fields: any): any
	local row = {
		id = "gemini",
		harness = "acp.gemini",
		name = "Gemini CLI",
		version = "0.66.0",
		about = "Google's official CLI for Gemini.",
		by = "Google",
		readiness = "ready",
		added = "0.66.0",
		adding = false,
		delisted = false,
		own = false,
	}
	for key, v in fields or {} do
		row[key] = v
	end
	return row
end

local function harness_row(problem: string, fields: any?): any
	local row = {
		id = "acp.gemini",
		name = "Gemini CLI",
		registry = true,
		installed = false,
		problem = problem,
		can_install = false,
		enabled = false,
		installing = false,
		login = "idle",
		accounts = {},
		fields = { "binary", "env", "sign_in_method" },
	}
	for key, value in fields or {} do
		row[key] = value
	end
	return row
end

local function broken(app: any, problem: string, registry_fields: any?, target: string?, harness_fields: any?)
	app:set_state("acp_registry", { state = "ready", offline = false, agents = { registry_row(registry_fields) } })
	app:set_state("agents", { state = "ready", target = target, list = { harness_row(problem, harness_fields) } })
	settle(app)
end

local function settings_calls(app: any): string
	local list = (app:state("settings_stub_calls") :: any) or {}
	return table.concat(list, ",")
end

test("a missing registry install stays a card and Reinstall adds the same agent again", function()
	local app = open()
	broken(app, "registry_missing")
	expect(shows(app, "Gemini CLI")).to_be(true)
	expect(shows(app, "Its installed files are missing.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Reinstall"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	app:click(`{PAGE} >> role:button "Reinstall"`)
	settle(app)
	expect(calls(app):find("registry.add:gemini", 1, true) ~= nil).to_be(true)
	expect(shows(app, "Its installed files are missing.")).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Gemini CLI settings"`)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a registry agent with no build stays enabled and switchable without a repair action", function()
	local app = open()
	broken(app, "registry_no_build", { readiness = "no-build" }, nil, { installed = true, enabled = true })
	expect(shows(app, "Gemini CLI")).to_be(true)
	expect(shows(app, "The registry has no build for this device.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Reinstall"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	local switch = `{PAGE} >> role:switch "Gemini CLI on"`
	expect(app:has(switch)).to_be(true)
	expect(app:tree(switch)).never.to_contain("unchecked")
	app:click(switch)
	settle(app)
	expect(settings_calls(app):find("agents.set_enabled:acp.gemini:false", 1, true) ~= nil).to_be(true)
	expect(app:tree(switch)).to_contain("unchecked")
	app:click(switch)
	settle(app)
	expect(settings_calls(app):find("agents.set_enabled:acp.gemini:true", 1, true) ~= nil).to_be(true)
	expect(app:tree(switch)).never.to_contain("unchecked")
	expect(calls(app):find("registry.add:gemini", 1, true)).to_be(nil)
	expect(app:error()).to_be_nil()
end)

test("a missing own agent stays visible without registry repair", function()
	local app = open()
	broken(app, "registry_missing", { own = true })
	expect(shows(app, "Its installed files are missing.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Reinstall"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("a missing delisted agent stays visible without registry repair", function()
	local app = open()
	broken(app, "registry_missing", { delisted = true })
	expect(shows(app, "Its installed files are missing.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Reinstall"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Install"`)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("a missing registry install on Cloud has no repair action", function()
	local app = open()
	broken(app, "registry_missing", nil, "cloud")
	expect(shows(app, "Its installed files are missing.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Reinstall"`)).to_be(false)
	expect(app:error()).to_be_nil()
end)
