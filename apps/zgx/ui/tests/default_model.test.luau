local function settle(app: any)
	app:frames(30)
end

local function chat_app(where: string): any
	local app = mount("chat_fixture.luau")
	app:resize(960, 760)
	app:command(where)
	settle(app)
	return app
end

local function chosen(app: any, value: string?)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	local models = {}
	for _, m in catalog.models do
		local row = table.clone(m)
		row.user_default = if m.value == value then true else nil
		table.insert(models, row)
	end
	catalog.models = models
	app:set_state("chat.catalog", catalog)
end

test("default model a new chat starts on the agent's chosen default", function()
	local app = chat_app("go_s2")
	expect(app:state("chat_model")).to_be("sonnet")
	chosen(app, "fusion")
	settle(app)
	expect(app:state("chat_model")).to_be("sonnet")
	app:command("go_home")
	settle(app)
	expect(app:state("chat_model")).to_be("fusion")
	chosen(app, nil)
	expect(app:error()).to_be(nil)
end)

test("default model outranks a model a plugin asks new chats to use", function()
	local app = chat_app("go_home")
	chosen(app, "fusion")
	settle(app)
	expect(app:state("chat_model")).to_be("opus")
	app:set_state("chat_new_defaults_plugin", 0)
	app:set_state("plugins.new_chat_model", { model = "opus", effort = "low", seq = 7 })
	settle(app)
	expect(app:state("chat_model")).to_be("fusion")
	chosen(app, nil)
	expect(app:error()).to_be(nil)
end)

local function codex_arrives(app: any, device: string?, claude_default: string?)
	local c = table.clone(app:state("chat.catalog") :: any)
	local models = {}
	for _, m in c.models do
		local row = table.clone(m)
		row.user_default = if m.value == claude_default then true else nil
		table.insert(models, row)
	end
	table.insert(models, { value = "codex/gpt-a", label = "GPT A", harness = "codex" })
	table.insert(models, { value = "codex/gpt-b", label = "GPT B", harness = "codex", user_default = true })
	app:set_state("chat.catalog", { state = "ready", complete = true, device = device, harnesses = c.harnesses, models = models })
	settle(app)
end

local function saved_default(app: any, value: string)
	local d = table.clone((app:state("chat_new_defaults") or {}) :: any)
	d.model = value
	app:set_state("chat_new_defaults", d)
end

test("default model waits for the new chat's agent and device before applying", function()
	local app = chat_app("go_s2")
	saved_default(app, "codex/gpt-a")
	app:command("go_home")
	settle(app)
	expect(app:state("chat_model")).to_be("codex/gpt-a")
	codex_arrives(app, "box")
	expect(app:state("chat_model")).to_be("codex/gpt-a")
	codex_arrives(app, nil)
	expect(app:state("chat_model")).to_be("codex/gpt-b")
	expect(app:error()).to_be(nil)
end)

test("default model leaves a model picked while its agent is still loading", function()
	local app = chat_app("go_s2")
	saved_default(app, "codex/gpt-a")
	app:command("go_home")
	settle(app)
	app:set_state("chat_model", "sonnet")
	settle(app)
	codex_arrives(app, nil, "fusion")
	expect(app:state("chat_model")).to_be("sonnet")
	expect(app:error()).to_be(nil)
end)

test("default model hidden models kept on this computer move to the engine once", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:set_state("settings_stub_agent_models", {})
	app:set_state("model_hidden", { ["claude-code/opus"] = true, ["claude-code/sonnet"] = true })
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
			{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
		},
	})
	settle(app)
	local calls = (app:state("settings_stub_calls") :: any) or {}
	expect(table.find(calls, "settings.engine:SetAgentModels:claude-code:hidden-add=sonnet:here")).never.to_be_nil()
	expect(next((app:state("model_hidden") or {}) :: any)).to_be(nil)
	local saved = ((app:state("settings_stub_agent_models") :: any) or {})["|claude-code"]
	expect(saved.hidden[1]).to_be("sonnet")
	expect(#saved.hidden).to_be(1)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

local function migrate(app: any, stored: any, legacy: { [string]: boolean })
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = stored })
	app:set_state("model_hidden", legacy)
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
			{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
		},
	})
	settle(app)
end

local function moves(app: any): number
	local n = 0
	for _, c in ((app:state("settings_stub_calls") :: any) or {}) do
		if string.find(c, "settings.engine:SetAgentModels:", 1, true) == 1 then
			n += 1
		end
	end
	return n
end

test("default model hidden models kept on this computer never hide the saved default", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	migrate(app, { default = "gone" }, { ["claude-code/gone"] = true, ["claude-code/sonnet"] = true })
	expect(next((app:state("model_hidden") or {}) :: any)).to_be(nil)
	local saved = ((app:state("settings_stub_agent_models") :: any) or {})["|claude-code"]
	expect(saved.default).to_be("gone")
	expect(#saved.hidden).to_be(1)
	expect(saved.hidden[1]).to_be("sonnet")
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("default model hidden models the engine refuses are forgotten, not sent again", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	migrate(app, {}, { ["claude-code/"] = true })
	expect(next((app:state("model_hidden") or {}) :: any)).to_be(nil)
	local sent = moves(app)
	expect(sent).to_be(1)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	app:set_state("chat.catalog", catalog)
	settle(app)
	expect(moves(app)).to_be(sent)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("hidden model migration keeps valid ids when one id is rejected", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	migrate(app, {}, { ["claude-code/"] = true, ["claude-code/sonnet"] = true })
	local calls = (app:state("settings_stub_calls") :: any) or {}
	expect(table.find(calls, "settings.engine:SetAgentModels:claude-code:hidden-add=&hidden-add=sonnet:here")).never.to_be_nil()
	expect(table.find(calls, "settings.engine:SetAgentModels:claude-code:hidden-add=sonnet:here")).never.to_be_nil()
	expect(moves(app)).to_be(2)
	expect(next((app:state("model_hidden") or {}) :: any)).to_be(nil)
	local saved = ((app:state("settings_stub_agent_models") :: any) or {})["|claude-code"]
	expect(saved.hidden[1]).to_be("sonnet")
	expect(#saved.hidden).to_be(1)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("hidden model migration keeps valid ids at the cap without retrying forever", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	local full = {}
	for i = 1, 500 do
		table.insert(full, `model-{i}`)
	end
	migrate(app, { hidden = full }, { ["claude-code/opus"] = true })
	expect(moves(app)).to_be(1)
	expect((app:state("model_hidden") :: any)["claude-code/opus"]).to_be(true)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	app:set_state("chat.catalog", catalog)
	settle(app)
	expect(moves(app)).to_be(1)
	expect((app:state("model_hidden") :: any)["claude-code/opus"]).to_be(true)
	app:set_state("model_hidden", {})
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("hidden model migration keeps valid ids when the engine file refuses the save", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:set_state("settings_stub_agent_models_file", "newer")
	migrate(app, {}, { ["claude-code/opus"] = true })
	expect(moves(app)).to_be(1)
	expect((app:state("model_hidden") :: any)["claude-code/opus"]).to_be(true)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	app:set_state("chat.catalog", catalog)
	settle(app)
	expect(moves(app)).to_be(1)
	expect((app:state("model_hidden") :: any)["claude-code/opus"]).to_be(true)
	app:set_state("model_hidden", {})
	app:set_state("settings_stub_agent_models_file", nil)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("hidden model migration waits behind a model choice save", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:set_state("settings_stub_agent_models", {})
	app:set_state("settings_stub_agent_models_wait", true)
	app:command("fixture.star")
	settle(app)
	expect(moves(app)).to_be(1)
	app:set_state("model_hidden", { ["claude-code/opus"] = true })
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/opus", label = "Opus", harness = "claude-code" },
			{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code" },
		},
	})
	settle(app)
	expect(moves(app)).to_be(1)
	app:command("settings_stub.answer_agent_models")
	settle(app)
	expect(moves(app)).to_be(2)
	local calls = (app:state("settings_stub_calls") :: any) or {}
	local star = table.find(calls, "settings.engine:SetAgentModels:claude-code:favorite-add=sonnet:here")
	local hide = table.find(calls, "settings.engine:SetAgentModels:claude-code:hidden-add=opus:here")
	expect(star ~= nil and hide ~= nil and star < hide).to_be(true)
	app:command("settings_stub.answer_agent_models")
	settle(app)
	expect(next((app:state("model_hidden") or {}) :: any)).to_be(nil)
	app:set_state("settings_stub_agent_models_wait", false)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("default model picker favorites kept on this computer move to the engine once", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:set_state("settings_stub_agent_models", {})
	app:set_state("model_favorites", { ["claude-code/gone"] = true, ["claude-code/opus"] = true, ["claude-code/sonnet"] = true })
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/opus", label = "Opus", harness = "claude-code", favorite = false },
			{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code", favorite = false },
		},
	})
	settle(app)
	local calls = (app:state("settings_stub_calls") :: any) or {}
	expect(table.find(calls, "settings.engine:SetAgentModels:claude-code:favorite-add=gone&favorite-add=opus&favorite-add=sonnet:here")).never.to_be_nil()
	expect(next((app:state("model_favorites") or {}) :: any)).to_be(nil)
	local saved = ((app:state("settings_stub_agent_models") :: any) or {})["|claude-code"]
	expect(saved.favorites[1]).to_be("gone")
	expect(saved.favorites[2]).to_be("opus")
	expect(saved.favorites[3]).to_be("sonnet")
	local sent = moves(app)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	app:set_state("chat.catalog", catalog)
	settle(app)
	expect(moves(app)).to_be(sent)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("default model picker migration does not reimport a model unstarred in a pending save", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:set_state("settings_stub_agent_models", {})
	app:set_state("settings_stub_agent_models_wait", true)
	app:command("fixture.star")
	settle(app)
	app:command("fixture.unstar")
	app:set_state("model_favorites", { ["claude-code/sonnet"] = true })
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code", favorite = false },
		},
	})
	settle(app)
	expect(moves(app)).to_be(1)
	app:command("settings_stub.answer_agent_models")
	settle(app)
	expect(moves(app)).to_be(2)
	app:command("settings_stub.answer_agent_models")
	settle(app)
	expect(moves(app)).to_be(2)
	local saved = ((app:state("settings_stub_agent_models") :: any) or {})["|claude-code"]
	expect(#saved.favorites).to_be(0)
	expect(next((app:state("model_favorites") or {}) :: any)).to_be(nil)
	app:set_state("settings_stub_agent_models_wait", false)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("default model picker favorites do not migrate from another device's catalog", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	settle(app)
	app:set_state("settings_stub_agent_models", {})
	app:set_state("model_favorites", { ["claude-code/opus"] = true })
	app:set_state("chat.catalog", {
		state = "ready",
		complete = true,
		device = "box",
		harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
		models = {
			{ value = "claude-code/opus", label = "Opus", harness = "claude-code", favorite = false },
		},
	})
	settle(app)
	expect(moves(app)).to_be(0)
	expect((app:state("model_favorites") :: any)["claude-code/opus"]).to_be(true)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)

test("default model picker keeps local stars when migration exceeds the limit", function()
	local app = mount("shell_fixture.luau")
	settle(app)
	local full = {}
	for i = 1, 500 do
		table.insert(full, `model-{i}`)
	end
	app:set_state("settings_stub_agent_models", { ["|claude-code"] = { favorites = full } })
	app:set_state("model_favorites", { ["claude-code/opus"] = true })
	app:set_state("chat.catalog", { state = "ready", complete = true, harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } }, models = {} })
	settle(app)
	expect(moves(app)).to_be(1)
	expect((app:state("model_favorites") :: any)["claude-code/opus"]).to_be(true)
	app:set_state("settings_stub_agent_models", {})
	expect(app:error()).to_be(nil)
end)
