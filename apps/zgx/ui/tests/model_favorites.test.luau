local function settle(app: any)
	app:frames(30)
end

local function calls(app: any): { string }
	return (app:state("settings_stub_calls") :: any) or {}
end

local function open(app: any)
	app:click('role:button "Model"')
	settle(app)
	app:click(".folded")
	settle(app)
end

local LEGACY = "account/model_favorites.luau::model_favorites"
local PICKERS = "ds/model_picker.luau::model_favorites"

local function picker(device: string?, bare: boolean?): any
	local app = mount("model_favorites_fixture.luau")
	app:resize(600, 700)
	app:set_state("test_bare_picker", bare == true)
	app:set_state("test_favorite_device", device)
	app:set_state("settings_stub_agent_models", {})
	settle(app)
	return app
end

local function toggle(app: any, model: string, button: string)
	app:hover(`role:option "{model}"`)
	settle(app)
	app:click(`role:option "{model}" >> role:button "{button}"`)
	settle(app)
	expect(app:error()).to_be(nil)
end

test("model picker sends the desired star state to the local engine", function()
	local app = picker()
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = { favorites = { "sonnet" } } })
	open(app)
	toggle(app, "Sonnet", "Unstar")
	expect(table.find(calls(app), "settings.engine:SetAgentModels:claude-code:favorite-remove=sonnet:here")).never.to_be_nil()
	expect(#app:state("settings_stub_agent_models")["|claude-code"].favorites).to_be(0)
	toggle(app, "Opus", "Star")
	expect(table.find(calls(app), "settings.engine:SetAgentModels:claude-code:favorite-add=opus:here")).never.to_be_nil()
	expect(app:state("settings_stub_agent_models")["|claude-code"].favorites[1]).to_be("opus")
	expect(next(app:state(LEGACY) or {})).to_be(nil)
end)

test("model picker sends a remote star only to that device and no star on Cloud", function()
	local app = picker("box")
	open(app)
	toggle(app, "Opus", "Star")
	expect(table.find(calls(app), "settings.engine:SetAgentModels:claude-code:favorite-add=opus:box")).never.to_be_nil()
	local saved = app:state("settings_stub_agent_models")
	expect(saved["box|claude-code"].favorites[1]).to_be("opus")
	expect(saved["|claude-code"]).to_be(nil)
	app:key("Escape")
	app:key("Escape")
	settle(app)
	app:set_state("test_favorite_device", "cloud")
	open(app)
	app:hover('role:option "Opus"')
	settle(app)
	expect(app:has('role:option "Opus" >> role:button "Star"')).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("model picker keeps a legacy star visible until it is unstarred", function()
	local app = picker()
	app:set_state(LEGACY, { ["claude-code/opus"] = true })
	open(app)
	toggle(app, "Opus", "Unstar")
	expect(table.find(calls(app), "settings.engine:SetAgentModels:claude-code:favorite-remove=opus:here")).never.to_be_nil()
	expect((app:state(LEGACY) or {})["claude-code/opus"]).to_be(nil)
end)

test("model picker shows stars without the app store and moves them when the store arrives", function()
	local before = picker(nil, true)
	before:set_state(PICKERS, { ["claude-code/opus"] = true })
	open(before)
	before:hover('role:option "Opus"')
	settle(before)
	expect(before:has('role:option "Opus" >> role:button "Unstar"')).to_be(true)

	local app = picker()
	open(app)
	app:hover('role:option "Opus"')
	settle(app)
	expect(app:has('role:option "Opus" >> role:button "Unstar"')).to_be(true)
	expect(app:state(LEGACY)["claude-code/opus"]).to_be(true)
	expect(next(app:state(PICKERS) or {})).to_be(nil)
	expect(app:error()).to_be(nil)
end)
