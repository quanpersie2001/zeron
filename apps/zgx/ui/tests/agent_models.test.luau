local PAGE = "#settings-page"
local NAV = "#settings-nav"

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function clear(app: any)
	app:set_state("account/model_favorites.luau::model_favorites", {})
	app:set_state("model_favorites_moved", 0)
	app:set_state("settings_stub_agent_models", {})
	app:set_state("settings_stub_agent_models_mode", "ok")
	app:set_state("settings_stub_agent_models_wait", false)
end

local function saved(app: any, key: string?): any
	return ((app:state("settings_stub_agent_models") or {}) :: any)[key or "|claude-code"] or {}
end

local function hidden(app: any, key: string?): { [string]: boolean }
	local harness = string.match(key or "|claude-code", "|(.+)$")
	local out = {}
	for _, id in saved(app, key).hidden or {} do
		out[`{harness}/{id}`] = true
	end
	return out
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
	app:click(`{NAV} >> role:tab "Harnesses"`)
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

local function choose_device(app: any, label: string)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click(`role:menuitem "{label}"`)
	app:frames(30)
end

local function cloud(app: any)
	choose_device(app, "Cloud")
end

local function box(app: any)
	choose_device(app, "devbox")
end

local function mac(app: any)
	choose_device(app, "MacBook Pro")
end

local function calls(app: any): { string }
	return (app:state("settings_stub_calls") :: any) or {}
end

local function asked(app: any, want: string): boolean
	return table.find(calls(app), want) ~= nil
end

local function call_count(app: any, want: string): number
	local n = 0
	for _, c in calls(app) do
		if c == want then
			n += 1
		end
	end
	return n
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

local function catalog(app: any, models: { any }, device: string?, updates: { any }?)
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
		update_required = updates,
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
	expect(shows(app, PAGE, "Saved on this device")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab shows for an agent without Runtime as General and Models", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("cursor", "Cursor", "cursor") } })
	app:frames(20)
	catalog(app, { { value = "cursor/cursor-1", label = "Cursor One", harness = "cursor" } })
	settings(app, "Cursor")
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
	expect(app:has(`{PAGE} >> role:switch "Show Opus in the model picker"`)).to_be(false)
	app:click(`{PAGE} >> role:checkbox "1 hidden"`)
	app:frames(10)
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
	expect(app:tree(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)).to_contain("disabled")
	app:click(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

local MORE = `{PAGE} >> #catalog-card >> role:button "More model actions"`
local SHOW = 'role:menuitem "Show all models"'
local HIDE = 'role:menuitem "Hide all models"'

local function bulk(app: any, item: string)
	app:click(MORE)
	app:frames(10)
	app:click(item)
end

test("models tab Hide all hides every model but the default", function()
	local app = open(false)
	catalog(app, {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code", default = true },
		{ value = "claude-code/haiku", label = "Haiku", harness = "claude-code" },
	})
	models_tab(app, "Claude Code")
	bulk(app, HIDE)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(true)
	expect(hidden(app)["claude-code/haiku"]).to_be(true)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(shows(app, PAGE, "2 hidden")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab both visibility actions work with a partly hidden catalog", function()
	local app = open(false)
	catalog(app, claude_models())
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = {
		hidden = { "opus" }, custom = { { id = "gateway" } },
	} })
	models_tab(app, "Claude Code")
	app:click(MORE)
	app:frames(10)
	expect(app:tree(SHOW)).never.to_contain("disabled")
	expect(app:tree(HIDE)).never.to_contain("disabled")
	app:click(HIDE)
	app:frames(10)
	expect(hidden(app)["claude-code/opus"]).to_be(true)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(hidden(app)["claude-code/haiku"]).to_be(true)
	expect(hidden(app)["claude-code/gateway"]).to_be(nil)
	app:click(MORE)
	app:frames(10)
	expect(app:tree(HIDE)).to_contain("disabled")
	app:click(SHOW)
	app:frames(10)
	expect(#saved(app).hidden).to_be(0)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab Hide all without a default keeps the first", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	bulk(app, HIDE)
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
	expect(app:has(`{PAGE} >> role:button "Hide all"`)).to_be(false)
	app:click(MORE)
	app:frames(10)
	expect(app:tree(SHOW)).to_contain("disabled")
	expect(app:tree(HIDE)).never.to_contain("disabled")
	app:click(HIDE)
	app:frames(10)
	local models = app:state("chat.catalog").models
	expect(models[2].hidden).to_be(true)
	expect(models[3].hidden).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Show all"`)).to_be(false)
	app:click(MORE)
	app:frames(10)
	expect(app:tree(HIDE)).to_contain("disabled")
	expect(app:tree(SHOW)).never.to_contain("disabled")
	app:click(SHOW)
	app:frames(10)
	models = app:state("chat.catalog").models
	expect(models[2].hidden).to_be(nil)
	expect(models[3].hidden).to_be(nil)
	expect(hidden(app)["claude-code/opus"]).to_be(nil)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(hidden(app)["claude-code/haiku"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab search is the first catalog row and filters by label or id", function()
	local app = open(false)
	local list = {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/x1", label = "Café", harness = "claude-code" },
	}
	for i = 1, 9 do
		table.insert(list, { value = `claude-code/m{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	catalog(app, list)
	models_tab(app, "Claude Code")
	local function frame(target: string)
		local line = app:tree(`{PAGE} >> {target}`):match("[^\n]+") or ""
		local x, y, w, h = line:match("(%-?[%d.]+),(%-?[%d.]+) ([%d.]+)x([%d.]+)")
		return { x = tonumber(x) :: number, y = tonumber(y) :: number, w = tonumber(w) :: number, h = tonumber(h) :: number }
	end
	local page = frame("#setting-models")
	local refresh = frame('#catalog-card >> role:button "Refresh models"')
	local more = frame('#catalog-card >> role:button "More model actions"')
	local first = frame('#catalog-card >> role:switch "Show Opus in the model picker"')
	local second = frame('#catalog-card >> role:switch "Show Café in the model picker"')
	expect(app:has(`{PAGE} >> #catalog-card >> role:textbox "Search models"`)).to_be(true)
	expect(refresh.h).to_be(28)
	expect(more.y + more.h / 2).to_be(refresh.y + refresh.h / 2)
	expect(more.x - refresh.x - refresh.w).to_be(4)
	expect(page.x + page.w - more.x - more.w).to_be(5) -- card edge + space.1
	expect(page.x + page.w - first.x - first.w).to_be(17)
	expect(second.y - first.y).to_be(49) -- 48 pt row + rule
	expect(first.y - refresh.y).to_be(45) -- 36 pt search row, rule, centred controls
	app:fill(`{PAGE} >> role:textbox "Search models"`, "opus")
	app:frames(10)
	expect(shows(app, PAGE, "Opus")).to_be(true)
	expect(shows(app, PAGE, "Model 3")).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "M4")
	app:frames(10)
	expect(shows(app, PAGE, "Model 4")).to_be(true)
	expect(shows(app, PAGE, "Opus")).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "cafe")
	app:frames(10)
	expect(shows(app, PAGE, "Café")).to_be(true)
	expect(shows(app, PAGE, "Model 4")).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "zzzz")
	app:frames(10)
	expect(shows(app, PAGE, "Nothing matches “zzzz”")).to_be(true)
	expect(shows(app, PAGE, "look in the other tab")).to_be(false)
	app:click(`{PAGE} >> role:button "Clear search"`)
	app:frames(10)
	expect(shows(app, PAGE, "Opus")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab search stays available when a catalog shrinks", function()
	local app = open(false)
	local list = claude_models()
	for i = 1, 7 do
		table.insert(list, { value = `claude-code/m{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	catalog(app, list)
	models_tab(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Search models"`, "Model 5")
	app:frames(20)
	catalog(app, claude_models())
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Search models"`)).to_be("Model 5")
	expect(shows(app, PAGE, "Nothing matches “Model 5”")).to_be(true)
	app:click(`{PAGE} >> role:button "Clear search"`)
	app:frames(20)
	app:click(`{PAGE} >> role:button "Move Sonnet up"`)
	app:frames(10)
	expect(saved(app).order[1]).to_be("sonnet")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab keeps actions reachable beside a long updated name", function()
	local app = open(false)
	local list = claude_models()
	catalog(app, list)
	models_tab(app, "Claude Code")
	app:resize(900, 900)
	local label = "Sonnet · " .. string.rep("long model name ", 6) .. "v2"
	list[2].label = label
	catalog(app, list)
	app:click(`{PAGE} >> role:button "Move {label} up"`)
	app:frames(10)
	expect(saved(app).order[1]).to_be("sonnet")
	app:click(`{PAGE} >> role:button "Move {label} down"`)
	app:frames(10)
	expect(saved(app).order[2]).to_be("sonnet")
	app:click(`{PAGE} >> role:button "Star {label}"`)
	app:frames(10)
	expect(saved(app).favorites[1]).to_be("sonnet")
	app:click(`{PAGE} >> role:switch "Show {label} in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/sonnet"]).to_be(true)
	expect(app:error()).to_be_nil()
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

test("models tab stays on a device switch and loads that device's models", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("codex", "Codex", "openai") } })
	app:frames(20)
	catalog(app, { { value = "codex/gpt-local", label = "Local GPT", harness = "codex" } })
	app:set_state("settings_stub_models", {
		["box|codex"] = {
			{ id = "gpt-box", label = "Box GPT", description = "On devbox" },
		},
	})
	models_tab(app, "Codex")
	expect(shows(app, PAGE, "Local GPT")).to_be(true)
	expect(asked(app, "settings.engine:ListModels:codex:box")).to_be(false)
	box(app)
	expect(app:state("settings_agent_tab_codex")).to_be("models")
	expect(app:has(`{PAGE} >> role:tab "Models"`)).to_be(true)
	expect(asked(app, "settings.engine:ListModels:codex:box")).to_be(true)
	expect(shows(app, PAGE, "Box GPT")).to_be(true)
	expect(shows(app, PAGE, "Local GPT")).to_be(false)
	local composer = app:state("chat.catalog") :: any
	expect(composer.device).to_be(nil)
	expect(composer.models[1].value).to_be("codex/gpt-local")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab asks this computer when the agent is off", function()
	local app = open(false)
	app:command("settings_stub.agent_off")
	app:frames(10)
	catalog(app, { { value = "codex/gpt-5.5", label = "GPT", harness = "codex" } })
	app:set_state("settings_stub_models", {
		["|claude-code"] = {
			{ id = "opus", label = "Own Opus" },
		},
	})
	models_tab(app, "Claude Code")
	expect(asked(app, "settings.engine:ListModels:claude-code:here")).to_be(true)
	expect(shows(app, PAGE, "Own Opus")).to_be(true)
	expect(shows(app, PAGE, "This agent lists no models.")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab lists its models again after a change made by the CLI", function()
	local app = open(false)
	app:command("settings_stub.agent_off")
	app:frames(10)
	catalog(app, { { value = "codex/gpt-5.5", label = "GPT", harness = "codex" } })
	app:set_state("settings_stub_models", { ["|claude-code"] = { { id = "opus", label = "Old Opus" } } })
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "Old Opus")).to_be(true)
	app:set_state("settings_stub_models", { ["|claude-code"] = { { id = "opus", label = "New Opus" } } })
	app:command("settings_stub.launch_saved_by_cli")
	app:frames(30)
	expect(call_count(app, "settings.engine:ListModels:claude-code:here")).to_be(2)
	expect(shows(app, PAGE, "New Opus")).to_be(true)
	expect(shows(app, PAGE, "Old Opus")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab loads its own list when the shared catalog is incomplete", function()
	local app = open(false)
	catalog(app, { { value = "codex/gpt-5.5", label = "GPT", harness = "codex" } })
	app:set_state("settings_stub_models", {
		["|claude-code"] = {
			{ id = "opus-own", label = "Own Opus" },
		},
	})
	models_tab(app, "Claude Code")
	expect(call_count(app, "settings.engine:ListModels:claude-code:here")).to_be(1)
	expect(shows(app, PAGE, "Own Opus")).to_be(true)
	catalog(app, claude_models())
	app:frames(20)
	expect(shows(app, PAGE, "Opus")).to_be(true)
	expect(shows(app, PAGE, "Own Opus")).to_be(false)
	expect(call_count(app, "settings.engine:ListModels:claude-code:here")).to_be(1)
	local composer = app:state("chat.catalog") :: any
	expect(composer.models[1].value).to_be("claude-code/opus")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab retries its own list on this computer", function()
	local app = open(false)
	catalog(app, { { value = "codex/gpt-5.5", label = "GPT", harness = "codex" } })
	app:set_state("settings_stub_models_mode", "offline")
	models_tab(app, "Claude Code")
	expect(asked(app, "settings.engine:ListModels:claude-code:here")).to_be(true)
	expect(shows(app, PAGE, "Couldn't load the models.")).to_be(true)
	app:set_state("settings_stub_models_mode", "ok")
	app:set_state("settings_stub_models", {
		["|claude-code"] = {
			{ id = "opus", label = "Own Opus" },
		},
	})
	app:click(`{PAGE} >> role:button "Try again"`)
	app:frames(30)
	expect(call_count(app, "settings.engine:ListModels:claude-code:here")).to_be(2)
	expect(shows(app, PAGE, "Own Opus")).to_be(true)
	expect(shows(app, PAGE, "Couldn't load the models.")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab says when a device catalog couldn't load and retries", function()
	local app = open(false)
	app:set_state("settings_stub_models_mode", "offline")
	box(app)
	settings(app, "Codex")
	app:click(`{PAGE} >> role:tab "Models"`)
	app:frames(30)
	expect(shows(app, PAGE, "Couldn't load the models.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Try again"`)).to_be(true)
	app:set_state("settings_stub_models_mode", "ok")
	app:set_state("settings_stub_models", {
		["box|codex"] = {
			{ id = "gpt-box", label = "Box GPT" },
		},
	})
	app:click(`{PAGE} >> role:button "Try again"`)
	app:frames(30)
	expect(shows(app, PAGE, "Box GPT")).to_be(true)
	expect(shows(app, PAGE, "Couldn't load the models.")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab ignores a late answer after leaving the device", function()
	local app = open(false)
	app:set_state("settings_stub_models_wait", true)
	app:set_state("settings_stub_models", {
		["box|codex"] = {
			{ id = "gpt-box", label = "Box GPT" },
		},
	})
	box(app)
	models_tab(app, "Codex")
	expect(call_count(app, "settings.engine:ListModels:codex:box")).to_be(1)
	app:click(`{PAGE} >> role:button "Back to Harnesses"`)
	app:frames(20)
	mac(app)
	app:command("settings_stub.answer_models")
	app:frames(20)
	box(app)
	models_tab(app, "Codex")
	expect(call_count(app, "settings.engine:ListModels:codex:box")).to_be(2)
	expect(shows(app, PAGE, "Box GPT")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab asks another device again when it's opened again", function()
	local app = open(false)
	app:set_state("settings_stub_models", { ["box|codex"] = { { id = "gpt-old", label = "Old GPT" } } })
	box(app)
	models_tab(app, "Codex")
	expect(shows(app, PAGE, "Old GPT")).to_be(true)
	app:set_state("settings_stub_models", { ["box|codex"] = { { id = "gpt-new", label = "New GPT" } } })
	app:click(`{PAGE} >> role:tab "General"`)
	app:frames(20)
	app:click(`{PAGE} >> role:tab "Models"`)
	app:frames(30)
	expect(call_count(app, "settings.engine:ListModels:codex:box")).to_be(2)
	expect(shows(app, PAGE, "New GPT")).to_be(true)
	expect(shows(app, PAGE, "Old GPT")).to_be(false)
	clear(app)
end)

test("models tab stays when a reload empties the list", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	expect(app:state("settings_agent_tab_claude-code")).to_be("models")
	app:set_state("settings_stub_models", { ["|claude-code"] = {} })
	catalog(app, {})
	app:frames(20)
	expect(app:state("settings_agent_tab_claude-code")).to_be("models")
	expect(app:has(`{PAGE} >> role:tab "Models"`)).to_be(true)
	expect(shows(app, PAGE, "This agent lists no models.")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab toggling counts the visible models once", function()
	local app = open(false)
	local list = {}
	for i = 1, 30 do
		table.insert(list, { value = `claude-code/m{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	catalog(app, list)
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:switch "Show Model 1 in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/m1"]).to_be(true)
	expect(shows(app, PAGE, "1 hidden")).to_be(true)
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
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = { hidden = { "gone" } } })
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "1 hidden")).to_be(false)
	expect(shows(app, PAGE, "Gone")).to_be(false)
	bulk(app, HIDE)
	app:frames(10)
	bulk(app, SHOW)
	app:frames(10)
	expect(hidden(app)["claude-code/gone"]).to_be(true)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab a chosen default model is saved on the device and stays in the picker", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Default model"`)
	app:frames(10)
	app:click('role:menuitem "Sonnet"')
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:default=sonnet:here")).to_be(true)
	expect(saved(app).default).to_be("sonnet")
	expect(shows(app, PAGE, "The default model stays in the picker.")).to_be(true)
	expect(app:tree(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)).to_contain("disabled")
	app:click(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)
	app:frames(10)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	app:click(`{PAGE} >> role:button "Default model"`)
	app:frames(10)
	app:click(`role:menuitem "The agent's own default"`)
	app:frames(10)
	expect(saved(app).default).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab custom footer cancels by Escape or Cancel and commits on Enter", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	local add = `{PAGE} >> #catalog-card >> role:button "Add custom model"`
	local field = `{PAGE} >> #catalog-card >> role:textbox "Model id"`
	expect(app:has(field)).to_be(false)
	for _, key in { "Escape", "Cancel", "Enter" } do
		app:click(add)
		app:frames(15)
		expect(app:text(field)).to_be("")
		app:fill(field, "gateway/next")
		if key == "Cancel" then
			app:click(`{PAGE} >> #catalog-card >> role:button "Cancel"`)
		else
			app:key(key)
		end
		app:frames(20)
		expect(app:has(field)).to_be(false)
		expect(app:has(add)).to_be(true)
		if key ~= "Enter" then
			expect(saved(app).custom).to_be(nil)
		end
	end
	expect(saved(app).custom[1].id).to_be("gateway/next")
	expect(app:error()).to_be_nil()
	clear(app)
end)

test("models tab adds and removes a custom model, refusing one the agent lists", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> #catalog-card >> role:button "Add custom model"`)
	app:frames(15)
	app:fill(`{PAGE} >> role:textbox "Model id"`, "opus")
	app:click(`{PAGE} >> role:button "Add"`)
	app:frames(10)
	expect(shows(app, PAGE, "The agent already lists that model.")).to_be(true)
	expect(saved(app).custom).to_be(nil)
	app:fill(`{PAGE} >> role:textbox "Model id"`, "-x")
	app:click(`{PAGE} >> role:button "Add"`)
	app:frames(10)
	expect(shows(app, PAGE, "A model id can't start with a dash.")).to_be(true)
	app:fill(`{PAGE} >> role:textbox "Model id"`, " gateway/next ")
	app:click(`{PAGE} >> role:button "Add"`)
	app:frames(10)
	expect(saved(app).custom[1].id).to_be("gateway/next")
	expect(shows(app, PAGE, "gateway/next")).to_be(true)
	expect(shows(app, PAGE, "Custom")).to_be(true)
	expect(app:has(`{PAGE} >> role:switch "Show gateway/next in the model picker"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:textbox "Model id"`)).to_be(false)
	app:click(`{PAGE} >> role:button "Remove gateway/next"`)
	app:frames(10)
	expect(#saved(app).custom).to_be(0)
	expect(app:has(`{PAGE} >> role:button "Remove gateway/next"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab keeps an uncommitted display name and its focus when the catalog grows", function()
	local app = open(false)
	local list = claude_models()
	catalog(app, list)
	app:set_state("settings_stub_agent_models", {
		["|claude-code"] = { custom = { { id = "gateway", label = "Gateway" } } },
	})
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Edit Gateway"`)
	app:frames(10)
	local field = `{PAGE} >> role:textbox "Display name"`
	app:fill(field, "Still typing")
	table.insert(list, { value = "claude-code/next", label = "Next", harness = "claude-code" })
	catalog(app, list)
	expect(app:has(`{PAGE} >> role:switch "Show Next in the model picker"`)).to_be(true)
	expect(app:tree(field)).to_contain("focused")
	expect(app:text(field)).to_be("Still typing")
	expect(saved(app).custom[1].label).to_be("Gateway")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab edits a custom model's display name and validated presets", function()
	local app = open(false)
	local list = claude_models()
	table.insert(list, {
		value = "claude-code/gateway/next",
		label = "Old Gateway",
		harness = "claude-code",
		custom = true,
	})
	catalog(app, list)
	app:set_state("settings_stub_agent_models", {
		["|claude-code"] = {
			custom = {
				{ id = "gateway/next", efforts = { "low", "futureEffort" }, options = { "fastMode", "futureOption" } },
			},
		},
	})
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Edit gateway/next"`)
	app:frames(10)
	expect(app:has(`{PAGE} >> role:textbox "Display name"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:checkbox "Service Tier"`)).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Display name"`, "Gateway Next")
	app:click(`{PAGE} >> role:button "Save display name"`)
	app:frames(10)
	expect(saved(app).custom[1].label).to_be("Gateway Next")
	expect(table.concat(saved(app).custom[1].efforts, ",")).to_be("low,futureEffort")
	expect(table.concat(saved(app).custom[1].options, ",")).to_be("fastMode,futureOption")
	expect(shows(app, PAGE, "Gateway Next")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Star Gateway Next"`)).to_be(true)

	app:scroll("#setting-models", 400)
	app:frames(10)
	app:click(`{PAGE} >> role:checkbox "High"`)
	app:frames(10)
	expect(table.concat(saved(app).custom[1].efforts, ",")).to_be("low,high")
	app:click(`{PAGE} >> role:checkbox "1M Context Window"`)
	app:frames(10)
	expect(table.concat(saved(app).custom[1].options, ",")).to_be("fastMode,contextWindow1m")
	app:click(`{PAGE} >> role:checkbox "200K Context Window"`)
	app:frames(10)
	expect(table.concat(saved(app).custom[1].options, ",")).to_be("fastMode,contextWindow")
	app:click(`{PAGE} >> role:checkbox "Fast Mode"`)
	app:frames(10)
	expect(table.concat(saved(app).custom[1].options, ",")).to_be("contextWindow")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab edits a Codex custom model's service tier preset", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("codex", "Codex", "openai") } })
	app:frames(20)
	catalog(app, { { value = "codex/gpt", label = "GPT", harness = "codex" } })
	app:set_state("settings_stub_agent_models", {
		["|codex"] = { custom = { { id = "gateway/codex", efforts = {}, options = {} } } },
	})
	models_tab(app, "Codex")
	app:click(`{PAGE} >> role:button "Edit gateway/codex"`)
	app:frames(10)
	expect(app:has(`{PAGE} >> role:checkbox "Fast Mode"`)).to_be(false)
	app:scroll("#setting-models", 400)
	app:frames(10)
	app:click(`{PAGE} >> role:checkbox "Service Tier"`)
	app:frames(10)
	expect(table.concat(saved(app, "|codex").custom[1].options, ",")).to_be("serviceTier")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab offers custom models only where the agent takes them", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("muse", "Muse", "muse") } })
	app:frames(20)
	catalog(app, { { value = "muse/m1", label = "Muse One", harness = "muse" } })
	models_tab(app, "Muse")
	expect(shows(app, PAGE, "Muse One")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Add custom model"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:textbox "Model id"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab moves a model up and keeps the new order", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Move Sonnet up"`)
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:order=sonnet,opus:here")).to_be(true)
	local tree = app:tree(PAGE)
	expect(tree:find("Sonnet", 1, true) < tree:find("Opus", 1, true)).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab marks lifecycle rows and shows update-required models separately", function()
	local app = open(false)
	catalog(app, {})
	app:set_state("settings_stub_models", {
		["|claude-code"] = {
			models = {
				{ id = "opus", label = "Opus" },
				{ id = "sonnet", label = "Sonnet" },
			},
			lifecycle = {
				opus = { legacy = true },
				sonnet = { badge = "new" },
			},
			updateRequired = {
				{ id = "next", label = "Claude Next", minCli = "2.1.330" },
			},
		},
	})
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "Opus")).to_be(true)
	expect(shows(app, PAGE, "Older")).to_be(true)
	expect(shows(app, PAGE, "Sonnet")).to_be(true)
	expect(shows(app, PAGE, "New")).to_be(true)
	expect(shows(app, PAGE, "Models need a CLI update")).to_be(true)
	expect(shows(app, PAGE, "Claude Next")).to_be(true)
	expect(shows(app, PAGE, "Requires CLI 2.1.330 or newer.")).to_be(true)
	expect(app:has(`{PAGE} >> role:switch "Show Claude Next in the model picker"`)).to_be(false)
	app:click(`{PAGE} >> role:button "Update"`)
	app:frames(10)
	expect(asked(app, "agents.update:claude-code")).to_be(true)
	catalog(app, claude_models(), nil, {
		{ value = "claude-code/next", label = "Claude Next", harness = "claude-code", min_cli = "2.1.330" },
		{ value = "codex/next", label = "Codex Next", harness = "codex", min_cli = "2.1.330" },
	})
	expect(shows(app, PAGE, "Claude Next")).to_be(true)
	expect(shows(app, PAGE, "Codex Next")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab refresh keeps the rows while one request is in flight", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_models_wait", true)
	local refresh = `{PAGE} >> role:button "Refresh models"`
	app:click(refresh)
	app:frames(10)
	expect(app:has(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)).to_be(true)
	app:click(refresh)
	expect(call_count(app, "settings.engine:ListModels:claude-code:here:force")).to_be(1)
	app:command("settings_stub.answer_models")
	app:frames(10)
	app:click(refresh)
	expect(call_count(app, "settings.engine:ListModels:claude-code:here:force")).to_be(2)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab saves another device's choices on that device", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("codex", "Codex", "openai") } })
	app:frames(20)
	app:set_state("settings_stub_models", {
		["box|codex"] = {
			{ id = "gpt-a", label = "Box A" },
			{ id = "gpt-b", label = "Box B" },
		},
	})
	box(app)
	models_tab(app, "Codex")
	expect(asked(app, "settings.engine:GetAgentModels:codex:box")).to_be(true)
	app:click(`{PAGE} >> role:switch "Show Box A in the model picker"`)
	app:frames(10)
	expect(hidden(app, "box|codex")["codex/gpt-a"]).to_be(true)
	expect(hidden(app, "|codex")["codex/gpt-a"]).to_be(nil)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab says when the device's Zeron can't save model choices", function()
	local app = open(false)
	catalog(app, claude_models())
	app:set_state("settings_stub_agent_models_mode", "outdated")
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "to change this.")).to_be(true)
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:hidden-add=opus:here")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

local function saves(app: any): number
	local n = 0
	for _, c in calls(app) do
		if string.find(c, "settings.engine:SetAgentModels:", 1, true) == 1 then
			n += 1
		end
	end
	return n
end

local function answer(app: any, last: boolean?)
	app:command(if last then "settings_stub.answer_last_agent_models" else "settings_stub.answer_agent_models")
	app:frames(10)
end

local function control_disabled(app: any, scope: string, text: string): boolean
	for line in app:tree(scope):gmatch("[^\n]+") do
		if line:find(text, 1, true) then
			return line:find("disabled", 1, true) ~= nil
		end
	end
	return false
end

local function toast_has(app: any, text: string): boolean
	for _, t in (app:state("ds_toasts") :: any) or {} do
		if type(t.title) == "string" and string.find(t.title, text, 1, true) then
			return true
		end
	end
	return false
end

test("models tab quick moves build on each other", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_agent_models_wait", true)
	app:click(`{PAGE} >> role:button "Move Sonnet up"`)
	app:click(`{PAGE} >> role:button "Move Haiku up"`)
	app:frames(10)
	expect(saves(app)).to_be(1)
	answer(app)
	expect(saves(app)).to_be(2)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:order=sonnet,haiku,opus:here")).to_be(true)
	answer(app)
	local tree = app:tree(PAGE)
	expect(tree:find("Haiku", 1, true) < tree:find("Opus", 1, true)).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab keeps keyboard focus on the next row when a hide finishes", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_agent_models_wait", true)
	app:click(`{PAGE} >> role:textbox "Search models"`)
	local switch = `{PAGE} >> role:switch "Show Opus in the model picker"`
	for _ = 1, 12 do
		app:key("Tab")
		app:frames(1)
		if shows(app, switch, "focused") then
			break
		end
	end
	expect(app:tree(switch)).to_contain("focused")
	app:key("Enter")
	app:key("Tab")
	app:frames(3)
	local next_star = `{PAGE} >> role:button "Star Sonnet"`
	expect(app:tree(next_star)).to_contain("focused")
	answer(app)
	expect(app:has(switch)).to_be(false)
	expect(app:tree(next_star)).to_contain("focused")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab two quick hides keep the last visible model", function()
	local app = open(false)
	catalog(app, {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
	})
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_agent_models_wait", true)
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:click(`{PAGE} >> role:switch "Show Sonnet in the model picker"`)
	app:frames(10)
	answer(app)
	answer(app)
	expect(saves(app)).to_be(1)
	expect(hidden(app)["claude-code/opus"]).to_be(true)
	expect(hidden(app)["claude-code/sonnet"]).to_be(nil)
	expect(app:state("settings_agent_model_shown_claude-code/sonnet")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab an older load doesn't undo a newer save", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_agent_models_wait", true)
	app:set_state("model_favorites_moved", ((app:state("model_favorites_moved") :: any) or 0) + 1)
	app:frames(10)
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:frames(10)
	answer(app, true)
	expect(shows(app, PAGE, "1 hidden")).to_be(true)
	answer(app)
	expect(shows(app, PAGE, "1 hidden")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab reopened during a save reads the choices after it", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_agent_models_wait", true)
	app:click(`{PAGE} >> role:switch "Show Opus in the model picker"`)
	app:frames(10)
	local written = app:state("settings_stub_agent_models")
	app:set_state("settings_stub_agent_models", {})
	local reads = call_count(app, "settings.engine:GetAgentModels:claude-code:here")
	app:click(`{PAGE} >> role:tab "General"`)
	app:frames(20)
	app:click(`{PAGE} >> role:tab "Models"`)
	app:frames(20)
	expect(call_count(app, "settings.engine:GetAgentModels:claude-code:here")).to_be(reads)
	app:set_state("settings_stub_agent_models", written)
	answer(app, true)
	expect(shows(app, PAGE, "1 hidden")).to_be(true)
	expect(call_count(app, "settings.engine:GetAgentModels:claude-code:here")).to_be(reads + 1)
	answer(app)
	expect(shows(app, PAGE, "1 hidden")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab a late add keeps the next model id typed", function()
	local app = open(false)
	catalog(app, claude_models())
	models_tab(app, "Claude Code")
	app:set_state("settings_stub_agent_models_wait", true)
	app:click(`{PAGE} >> #catalog-card >> role:button "Add custom model"`)
	app:frames(15)
	app:fill(`{PAGE} >> role:textbox "Model id"`, "first")
	app:click(`{PAGE} >> role:button "Add"`)
	app:frames(10)
	app:fill(`{PAGE} >> role:textbox "Model id"`, "second")
	app:frames(10)
	answer(app)
	expect(saved(app).custom[1].id).to_be("first")
	expect(app:text(`{PAGE} >> role:textbox "Model id"`)).to_be("second")
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab a removed custom model leaves another device's list", function()
	local app = open(false)
	app:set_state("agents", { state = "ready", list = { agent("codex", "Codex", "openai") } })
	app:frames(20)
	app:set_state("settings_stub_models", {
		["box|codex"] = { { id = "gpt-a", label = "Box A" }, { id = "mine", label = "mine" } },
	})
	app:set_state("settings_stub_agent_models", { ["box|codex"] = { custom = { { id = "mine" } } } })
	box(app)
	models_tab(app, "Codex")
	expect(app:has(`{PAGE} >> role:button "Remove mine"`)).to_be(true)
	app:set_state("settings_stub_models", { ["box|codex"] = { { id = "gpt-a", label = "Box A" } } })
	app:click(`{PAGE} >> role:button "Remove mine"`)
	app:frames(30)
	expect(app:has(`{PAGE} >> role:button "Remove mine"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:switch "Show mine in the model picker"`)).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

local function many(n: number): { any }
	local list = {}
	for i = 1, n do
		table.insert(list, { value = `claude-code/m{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	return list
end

test("models tab a move in a long list sends only the models put in order", function()
	local app = open(false)
	catalog(app, many(600))
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Move Model 2 up"`)
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:order=m2,m1:here")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab Hide all covers the entire catalog even when filtered and reports the limit", function()
	local app = open(false)
	catalog(app, many(600))
	models_tab(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Search models"`, "Model 600")
	app:frames(20)
	bulk(app, HIDE)
	app:frames(10)
	expect(toast_has(app, "Up to 500 models can be hidden.")).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab with no models still refreshes and adds a custom model", function()
	local app = open(false)
	catalog(app, { { value = "codex/gpt-5.5", label = "GPT", harness = "codex" } })
	app:set_state("settings_stub_models", { ["|claude-code"] = {} })
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "This agent lists no models.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Refresh models"`)).to_be(true)
	app:click(`{PAGE} >> #catalog-card >> role:button "Add custom model"`)
	app:frames(15)
	app:fill(`{PAGE} >> role:textbox "Model id"`, "gateway/next")
	app:click(`{PAGE} >> role:button "Add"`)
	app:frames(30)
	expect(saved(app).custom[1].id).to_be("gateway/next")
	expect(app:has(`{PAGE} >> role:button "Remove gateway/next"`)).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)

local function picker_rows(app: any): string
	local out = {}
	for name in app:tree(PAGE):gmatch('switch "Show (.-) in the model picker"') do
		table.insert(out, name)
	end
	return table.concat(out, ",")
end

test("models tab favorites sort first in one list and move in saved order", function()
	local app = open(false)
	catalog(app, many(5))
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = {
		order = { "m4", "m3", "m2", "m1" }, favorites = { "m1", "m3" },
	} })
	models_tab(app, "Claude Code")
	expect(picker_rows(app)).to_be("Model 3,Model 1,Model 4,Model 2,Model 5")
	expect(app:count(`{PAGE} >> #catalog-card >> .catalog-row`)).to_be(5)
	expect(app:count(`{PAGE} >> #catalog-card >> .settings-rule`)).to_be(6)
	expect(control_disabled(app, PAGE, 'button "Move Model 1 down"')).to_be(true)
	expect(control_disabled(app, PAGE, 'button "Move Model 4 up"')).to_be(true)
	app:click(`{PAGE} >> role:button "Move Model 1 up"`)
	app:frames(10)
	expect(picker_rows(app)).to_be("Model 1,Model 3,Model 4,Model 2,Model 5")
	app:click(`{PAGE} >> role:button "Unstar Model 1"`)
	app:frames(10)
	expect(picker_rows(app)).to_be("Model 3,Model 4,Model 1,Model 2,Model 5")
	expect(app:error()).to_be_nil()
	clear(app)
end)

test("models tab shows hidden rows muted in place without changing picker choices", function()
	local app = open(false)
	catalog(app, claude_models())
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = { hidden = { "sonnet" } } })
	models_tab(app, "Claude Code")
	local filter = `{PAGE} >> role:checkbox "1 hidden"`
	expect(picker_rows(app)).to_be("Opus,Haiku")
	app:click(filter)
	app:frames(10)
	expect(picker_rows(app)).to_be("Opus,Sonnet,Haiku")
	expect(app:tree(`{PAGE} >> .catalog-row[2] >> role:switch "Show Sonnet in the model picker"`)).to_contain("unchecked")
	expect(saves(app)).to_be(0)
	app:click(`{PAGE} >> role:button "Star Sonnet"`)
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:favorite-add=sonnet:here")).to_be(true)
	expect(picker_rows(app)).to_be("Sonnet,Opus,Haiku")
	app:click(filter)
	app:frames(10)
	expect(picker_rows(app)).to_be("Opus,Haiku")
	expect(hidden(app)["claude-code/sonnet"]).to_be(true)
	bulk(app, SHOW)
	app:frames(10)
	expect(picker_rows(app)).to_be("Sonnet,Opus,Haiku")
	expect(app:has(filter)).to_be(false)
	expect(app:error()).to_be_nil()
	clear(app)
end)

test("models tab reorder skips filtered models without displacing them", function()
	local app = open(false)
	catalog(app, claude_models())
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = { hidden = { "sonnet" } } })
	models_tab(app, "Claude Code")
	app:click(`{PAGE} >> role:button "Move Haiku up"`)
	app:frames(10)
	expect(table.concat(saved(app).order, ",")).to_be("haiku,sonnet,opus")
	expect(picker_rows(app)).to_be("Haiku,Opus")
	clear(app)
end)

test("models tab a missing favorite can only be unstarred", function()
	local app = open(false)
	catalog(app, claude_models())
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = { favorites = { "gone" } } })
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "gone")).to_be(true)
	expect(control_disabled(app, PAGE, 'switch "Show gone in the model picker"')).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Move gone up"`)).to_be(false)
	app:click(`{PAGE} >> role:button "Unstar gone"`)
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentModels:claude-code:favorite-remove=gone:here")).to_be(true)
	expect(#saved(app).favorites).to_be(0)
	expect(shows(app, PAGE, "gone")).to_be(false)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab capability hints come only from listed metadata", function()
	local app = open(false)
	app:set_state("chat.catalog", { state = "ready", complete = true, harnesses = {}, models = {} })
	app:set_state("settings_stub_models", {
		["|claude-code"] = {
			{ id = "opus", label = "Opus", reasoningLevels = { "high" } },
			{
				id = "sonnet",
				label = "Sonnet",
				options = {
					{
						id = "fastMode",
						label = "Fast mode",
						defaultChoice = "off",
						choices = { { id = "off", label = "Off" }, { id = "on", label = "On" } },
					},
				},
			},
			{ id = "haiku", label = "Haiku", default = true },
			{ id = "auto", label = "Auto" },
		},
	})
	models_tab(app, "Claude Code")
	expect(shows(app, PAGE, "Fast mode · No reasoning")).to_be(true)
	local _, hints = string.gsub(app:tree(PAGE), "No reasoning", "")
	expect(hints).to_be(2)
	expect(app:error()).to_be(nil)
	clear(app)
end)

test("models tab a large catalog grows its rows and searches the whole catalog", function()
	local app = open(false)
	local rows = {}
	for i = 1, 300 do
		table.insert(rows, { value = `claude-code/model-{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	catalog(app, rows)
	models_tab(app, "Claude Code")
	local function tab_to(label: string)
		local role = if label == "Search models" then "textbox" else "button"
		local target = `{PAGE} >> role:{role} "{label}"`
		for _ = 1, 500 do
			if app:tree(target):find("focused", 1, true) then return end
			app:key("Tab")
		end
		error(`Tab could not reach {label}`)
	end
	local mounted = app:count(`{PAGE} >> #catalog-card >> role:switch`)
	expect(mounted > 0 and mounted < 50).to_be(true)
	tab_to("Show 40 more")
	app:key("Enter")
	app:frames(12)
	expect(app:has(`{PAGE} >> role:switch "Show Model 41 in the model picker"`)).to_be(true)
	tab_to("Star Model 60")
	app:key("Enter")
	app:frames(20)
	expect(app:tree(PAGE)).to_contain('button "Unstar Model 60"')
	expect(app:tree(`{PAGE} >> role:button "Unstar Model 60"`)).to_contain("focused")
	app:key("Enter")
	app:frames(20)
	expect(app:tree(`{PAGE} >> role:button "Star Model 60"`)).to_contain("focused")
	tab_to("Search models")
	app:fill(`{PAGE} >> role:textbox "Search models"`, "Model 300")
	app:frames(20)
	expect(app:has(`{PAGE} >> role:switch "Show Model 300 in the model picker"`)).to_be(true)
	app:fill(`{PAGE} >> role:textbox "Search models"`, "")
	app:frames(20)
	mounted = app:count(`{PAGE} >> #catalog-card >> role:switch`)
	expect(mounted).to_be(40)
	expect(app:error()).to_be(nil)
	clear(app)
end)


test("models tab adding a custom model to a long catalog shows its row immediately", function()
	local app = open(false)
	local rows = {}
	for i = 1, 300 do
		table.insert(rows, { value = `claude-code/model-{i}`, label = `Model {i}`, harness = "claude-code" })
	end
	catalog(app, rows)
	models_tab(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Search models"`, "Model 300")
	app:click(`{PAGE} >> #catalog-card >> role:button "Add custom model"`)
	app:frames(15)
	app:fill(`{PAGE} >> role:textbox "Model id"`, "gateway/next")
	app:key("Enter")
	app:frames(30)
	expect(app:has(`{PAGE} >> role:button "Edit gateway/next"`)).to_be(true)
	expect(app:error()).to_be(nil)
	clear(app)
end)
