local PAGE = "#settings-page"
local NAV = "#settings-nav"

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function clear(app: any)
	app:set_state("model_hidden", {})
end

local function hidden(app: any): { [string]: boolean }
	return (app:state("model_hidden") or {}) :: any
end

local function open(with_cloud: boolean?): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	clear(app)
	app:command("settings_stub.sign_in")
	if with_cloud then
		app:command("cloud_stub.offer")
	end
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "Providers"`)
	app:frames(30)
	return app
end

local function settings(app: any, name: string)
	app:click(`{PAGE} >> role:button "{name} settings"`)
	app:frames(30)
end

local function models_tab(app: any, name: string)
	settings(app, name)
	app:click(`{PAGE} >> role:tab "Models"`)
	app:frames(30)
end

local function cloud(app: any)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "Cloud"')
	app:frames(30)
end

local function agent(id: string, name: string, mark: string): any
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
	}
end

local function catalog(app: any, models: { any }, device: string?)
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		device = device,
		harnesses = {
			{ id = "claude-code", label = "Claude", mark = "claude" },
			{ id = "codex", label = "Codex", mark = "openai" },
			{ id = "muse", label = "Muse", mark = "muse" },
		},
		models = models,
	})
	app:frames(15)
end

local function claude_models(): { any }
	return {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
		{ value = "claude-code/haiku", label = "Haiku", harness = "claude-code" },
	}
end

test("models tab lists only that agent's models", function()
	local app = open(false)
	local list = claude_models()
	table.insert(list, { value = "codex/gpt-5.5", label = "GPT", harness = "codex" })
	catalog(app, list)
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "Opus")).to_be(true)
	expect(shows(app, PAGE, "Sonnet")).to_be(true)
	expect(shows(app, PAGE, "Haiku")).to_be(true)
	expect(app:has(`{PAGE} >> role:switch "Show GPT in the model picker"`)).to_be(false)
	expect(shows(app, PAGE, "Hidden on this computer")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab shows for an agent without Runtime as General and Models", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("muse", "Muse Code", "muse") } })
	app:frames(20)
	catalog(app, { { value = "muse/muse-1", label = "Muse One", harness = "muse" } })
	settings(app, "Muse Code")
	expect(app:has(`{PAGE} >> role:tab "General"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:tab "Models"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:tab "Runtime"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab toggling a switch hides and shows the model", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	expect(hidden(app)["claude-code/opus"]).to_be(nil)
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(true)
	expect(shows(app, PAGE, "1 hidden")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Show all"`)).to_be(true)
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab the last visible model cannot be hidden", function()
	local app = open(false)
	catalog(app, {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
	})
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(true)
	expect(shows(app, PAGE, "At least one model stays in the picker.")).to_be(true)
	app:click(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab Hide all hides every model but the default", function()
	local app = open(false)
	catalog(app, {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code", default = true },
		{ value = "claude-code/haiku", label = "Haiku", harness = "claude-code" },
	})
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Hide all"`)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(true)
	expect(hidden(app)["claude-code/haiku"]).to_be(true)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(shows(app, PAGE, "2 hidden")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab Hide all without a default keeps the first", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Hide all"`)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(nil)
	expect(hidden(app)["claude-code/sonnet"]).to_be(true)
	expect(hidden(app)["claude-code/haiku"]).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab Show all unhides them all", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Hide all"`)
	app:frames(10)
	expect(app:has(`{PAGE} >> role:button "Show all"`)).to_be(true)
	app:click(`{PAGE} >> role:button "Show all"`)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(nil)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(hidden(app)["claude-code/haiku"]).to_be(nil)
	expect(app:has(`{PAGE} >> role:button "Hide all"`)).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab search filters by label or id and says when none match", function()
	local app = open(false)
	local list = {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
	}
	for i = 1, 9 do
		table.insert(list, { value = `claude-code/m{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	catalog(app, list)
	models_tab(app, "Claude Code")
	expect(app:has(`{PAGE} >> role:textbox "Search models"`)).to_be(true)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "opus")
	app:frames(10)
	expect(shows(app, PAGE, "Opus")).to_be(true)
	expect(shows(app, PAGE, "Model 3")).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "M4")
	app:frames(10)
	expect(shows(app, PAGE, "Model 4")).to_be(true)
	expect(shows(app, PAGE, "Opus")).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "zzzz")
	app:frames(10)
	expect(shows(app, PAGE, "No models match.")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab no search field with eight models or fewer", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	expect(app:has(`{PAGE} >> role:textbox "Search models"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab is not offered on Cloud", function()
	local app = open(true)
	local list = claude_models()
	table.insert(list, { value = "codex/gpt-5.5", label = "GPT", harness = "codex" })
	catalog(app, list)
	cloud(app)
	settings(app, "Codex")
	expect(app:has(`{PAGE} >> role:tab "Models"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:tab "General"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab follows the catalog's device and falls back when it leaves", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("codex", "Codex", "openai") } })
	app:frames(20)
	catalog(app, { { value = "codex/gpt-5.5", label = "GPT", harness = "codex" } })
	models_tab(app, "Codex")
	expect(app:state("settings_agent_tab_codex")).to_be("models")
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "devbox"')
	app:frames(30)
	expect(app:state("settings_agent_tab_codex")).to_be("general")
	expect(app:has(`{PAGE} >> role:tab "Models"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab a newly listed model appears in the list", function()
	local app = open(false)
	catalog(app, {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
	})
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "Haiku")).to_be(false)
	catalog(app, claude_models())
	expect(shows(app, PAGE, "Haiku")).to_be(true)
	expect(app:has(`{PAGE} >> role:switch "Show Haiku in the model picker"`)).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab hidden models the catalog dropped are left alone and not counted", function()
	local app = open(false)
	catalog(app, claude_models())
	app:set_state("model_hidden", { ["claude-code/gone"] = true })
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "1 hidden")).to_be(false)
	expect(shows(app, PAGE, "Gone")).to_be(false)
	expect(app:has(`{PAGE} >> role:button "Hide all"`)).to_be(true)
	app:click(`{PAGE} >> role:button "Hide all"`)
	app:frames(10)
	app:click(`{PAGE} >> role:button "Show all"`)
	app:frames(10)
	expect(hidden(app)["claude-code/gone"]).to_be(true)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)
