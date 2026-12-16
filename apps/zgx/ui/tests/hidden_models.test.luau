local function settle(app: any)
	app:frames(30)
end

local function mark(app: any, hide: (value: string) -> boolean?)
	local catalog = table.clone((app:state("chat.catalog") or { models = {} }) :: any)
	local models = {}
	for _, m in catalog.models or {} do
		local row = table.clone(m)
		row.hidden = hide(row.value)
		table.insert(models, row)
	end
	catalog.models = models
	app:set_state("chat.catalog", catalog)
end

local function hidden(app: any, value: string, on: boolean)
	local was: { [string]: boolean } = {}
	for _, m in ((app:state("chat.catalog") or { models = {} }) :: any).models or {} do
		was[m.value] = m.hidden
	end
	mark(app, function(v: string): boolean?
		if v == value then
			return if on then true else nil
		end
		return was[v]
	end)
end

local function clear(app: any)
	app:set_state("model_hidden", {})
	mark(app, function(): boolean?
		return nil
	end)
end

local function chip_text(app: any, name: string): string
	local out = {}
	for line in app:tree(`role:button "{name}"`):gmatch("[^\n]+") do
		if not line:find(" hidden", 1, true) then
			local text = line:match('text "([^"]+)"') or line:match('#[%w%-]+ "([^"]+)"')
			if text then
				table.insert(out, text)
			end
		end
	end
	return table.concat(out, " ")
end

local function chat_app(where: string): any
	local app = mount("chat_fixture.luau")
	app:resize(960, 760)
	app:command(where)
	settle(app)
	return app
end

test("hidden model rows leave the composer's picker and return when shown again", function()
	local app = chat_app("go_home")
	clear(app)
	app:click('role:button "Model"')
	settle(app)
	expect(app:has('role:option "Sonnet"')).to_be(true)
	hidden(app, "sonnet", true)
	settle(app)
	expect(app:has('role:option "Sonnet"')).to_be(false)
	expect(app:has('role:option "Opus"')).to_be(true)
	hidden(app, "sonnet", false)
	settle(app)
	expect(app:has('role:option "Sonnet"')).to_be(true)
	clear(app)
	expect(app:error()).to_be(nil)
end)

test("hidden model stays with an open chat and keeps its label", function()
	local app = chat_app("go_s2")
	clear(app)
	expect(app:state("chat_model")).to_be("sonnet")
	hidden(app, "sonnet", true)
	settle(app)
	expect(app:state("chat_model")).to_be("sonnet")
	expect(chip_text(app, "Model")).to_contain("Sonnet")
	app:click('role:button "Model"')
	settle(app)
	expect(app:has('role:option "Sonnet"')).to_be(true)
	clear(app)
	expect(app:error()).to_be(nil)
end)

test("hidden default stays with a chat that uses it implicitly, controls and all", function()
	local app = chat_app("go_s2")
	clear(app)
	app:command("catalog_marks_fusion_default")
	app:command("session_names_no_model")
	settle(app)
	hidden(app, "fusion", true)
	settle(app)
	expect(chip_text(app, "Model")).to_contain("Fusion")
	app:click('role:button "Model"')
	settle(app)
	expect(app:has('role:option "Fusion"')).to_be(true)
	expect(app:has('role:button "Lead"')).to_be(true)
	expect(app:has('"REASONING"')).to_be(true)
	clear(app)
	expect(app:error()).to_be(nil)
end)

test("hidden model is skipped by a new chat's default", function()
	local app = chat_app("go_home")
	clear(app)
	expect(app:state("chat_model")).to_be("opus")
	local catalog = table.clone((app:state("chat.catalog") :: any))
	catalog.complete = true
	app:set_state("chat.catalog", catalog)
	hidden(app, "opus", true)
	settle(app)
	expect(app:state("chat_model")).to_be("sonnet")
	expect(chip_text(app, "Model")).to_contain("Sonnet")
	clear(app)
	expect(app:error()).to_be(nil)
end)

local function probe_app(): any
	local app = mount("hidden_models_fixture.luau")
	app:resize(400, 200)
	clear(app)
	return app
end

test("hidden model filtering leaves one it doesn't mention visible", function()
	local app = probe_app()
	app:set_state("hidden_model_probe_hidden", {})
	app:command("hidden_models_probe")
	expect(app:state("hidden_model_probe")).to_be("true|claude-code/opus,claude-code/sonnet,codex/gpt-5.5")
	app:set_state("hidden_model_probe_hidden", { ["claude-code/opus"] = true })
	app:command("hidden_models_probe")
	expect(app:state("hidden_model_probe")).to_be("false|claude-code/sonnet,codex/gpt-5.5")
	app:set_state("model_hidden", { ["claude-code/sonnet"] = true })
	app:command("hidden_models_probe")
	expect(app:state("hidden_model_probe")).to_be("false|claude-code/sonnet,codex/gpt-5.5")
	app:set_state("hidden_model_probe_hidden", {})
	clear(app)
end)

test("hidden model filtering offers every model when a harness hides them all", function()
	local app = probe_app()
	app:set_state("hidden_model_probe_hidden", { ["claude-code/opus"] = true, ["claude-code/sonnet"] = true })
	app:command("hidden_models_probe")
	expect(app:state("hidden_model_probe")).to_be("false|claude-code/opus,claude-code/sonnet,codex/gpt-5.5")
	app:set_state("hidden_model_probe_hidden", {})
	clear(app)
end)

test("hidden models kept on this computer move to the engine, never hiding a whole agent", function()
	local app = probe_app()
	app:command("hidden_models_move_probe")
	expect(app:state("hidden_model_move_probe")).to_be("claude-code:3:gone,opus,sonnet|pi:3:moonshot/kimi,zai/air|codex:0:|grok:1:")
	clear(app)
end)

local PAGE = "#settings-page"

test("hidden model choices leave thread naming except the saved one", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	clear(app)
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/opus", label = "Opus", harness = "claude-code", hidden = true },
			{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code", hidden = true },
			{ value = "claude-code/haiku", label = "Haiku", harness = "claude-code" },
		},
	})
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(30)
	app:set_state("settings_titles", { harness = "claude-code", model = "opus" })
	app:frames(10)
	app:scroll(PAGE, 500)
	app:frames(5)
	app:click(`{PAGE} >> role:button "Thread naming"`)
	app:frames(10)
	expect(app:has('role:menuitem "Opus"')).to_be(true)
	expect(app:has('role:menuitem "Sonnet"')).to_be(false)
	expect(app:has('role:menuitem "Haiku"')).to_be(true)
	clear(app)
	expect(app:error()).to_be(nil)
end)
