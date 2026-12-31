local BOX = ".side-chat-tab >> role:textbox"
local MAIN = "#main-compose >> role:textbox"
local OPEN = '#session-lanes >> role:button "Open side chat Looking at the tests"'

local function open(main: boolean?, inspect_request: boolean?): any
	local app = mount(if inspect_request then "side_handoff_fixture.luau" else "lanes_fixture.luau")
	app:resize(1600, 1100)
	app:frames(30)
	if main then app:command("main_composer") else app:click(OPEN) end
	app:frames(30)
	expect(app:error()).to_be(nil)
	return app
end

local function active(app: any): string
	local panel = app:state("panel_sessions")["chat:chat-1"]
	for _, tab in panel.tabs do
		if tab.id == panel.active then return tab.chat end
	end
	error("no active tab")
end

local function mention(from: number): any
	return { id = "mention", from = from, to = from + 5, data = { kind = "chat", label = "token", link = "linked-mention" } }
end

test("side handoff keeps preceding text and atoms on inline completion", function()
	local app = open()
	app:fill(BOX, "keep token /sid")
	app:set_state("chat_lane_atoms_side-a", { mention(5) })
	app:frames(20)
	app:click('role:option "/side"')
	app:frames(30)
	expect(active(app)).never.to_be("side-a")
	app:click(OPEN)
	app:frames(30)
	expect(app:text(BOX)).to_contain("keep token")
	expect(app:text(BOX)).never.to_contain("/sid")
	expect(app:state("chat_lane_atoms_side-a")[1].data.link).to_be("linked-mention")
	expect(app:error()).to_be(nil)
end)

test("side handoff leaves every draft component intact when the original source disappears", function()
	local app = open()
	app:fill(BOX, "/side")
	app:key("Enter")
	app:frames(30)
	local id = active(app)
	app:command("children_missing")
	app:frames(20)
	app:fill(BOX, "/side café token")
	app:set_state(`chat_lane_atoms_{id}`, { mention(11) })
	app:set_state(`chat_lane_quotes_{id}`, { line = "quoted passage" })
	app:set_state("chat.composer.drafts", { [id] = { cargo = { { id = "file", kind = "file", name = "keep.txt", path = "/tmp/keep.txt" } } } })
	app:frames(20)
	app:key("Enter")
	app:frames(30)
	expect(active(app)).to_be(id)
	expect(app:text(BOX)).to_contain("/side café token")
	expect(app:state(`chat_lane_atoms_{id}`)[1].from).to_be(11)
	expect(app:state(`chat_lane_quotes_{id}`).line).to_be("quoted passage")
	expect(app:has('.side-chat-tab >> role:button "Remove keep.txt"')).to_be(true)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:error()).to_be(nil)
end)

for _, bare in { false, true } do
	test(`side handoff uses live lane selections over stale full access (bare={bare})`, function()
		local app = open()
		local slot = app:state("panel_sessions")["chat:chat-1"].active
		local source = table.clone(app:state(`chat.lane.{slot}.session`))
		source.access = "full"
		app:set_state(`chat.lane.{slot}.session`, source)
		app:frames(20)
		app:set_state("chat_lane_access_side-a", "supervised")
		app:set_state("chat_lane_model_side-a", "codex/gpt-6.1-mini")
		app:set_state("chat_lane_effort_side-a", "high")
		app:set_state("chat_lane_fast_side-a", true)
		app:set_state("chat_lane_plan_side-a", true)
		app:frames(20)
		app:fill(BOX, if bare then "/side" else "/side check this")
		app:key("Enter")
		app:frames(40)
		local id = active(app)
		if bare then
			app:fill(BOX, "check this")
			app:key("Enter")
			app:frames(40)
		end
		expect(app:state("calls")).to_contain(`pick:{id}:codex/gpt-6.1-mini:codex:high:supervised`)
		expect(app:state("calls")).to_contain(`mode:{id}:fast:plan`)
		expect(app:error()).to_be(nil)
	end)
end

for _, selected in { false, true } do
	test(`main side question sends live picks and inherits untouched settings (selected={selected})`, function()
		local app = open(true, true)
		if selected then
			app:set_state("chat_model", "codex/gpt-6.1-mini")
			app:set_state("chat_effort", "low")
			app:set_state("chat_fast", true)
			app:set_state("chat_options", { verbosity = "low" })
			app:set_state("chat_plan", true)
			app:frames(20)
		end
		expect(app:state("chat.session").model).to_be("claude-code/opus-5.5")
		app:fill(MAIN, "/side use the selected agent")
		app:key("Enter")
		app:frames(50)
		local req = app:state("test_side_request")
		expect(req.session).to_be(active(app))
		expect(req.model).to_be(if selected then "codex/gpt-6.1-mini" else "claude-code/opus-5.5")
		expect(req.harness).to_be(if selected then "codex" else "claude-code")
		expect(req.effort).to_be(if selected then "low" else "high")
		expect(req.access).to_be("supervised")
		expect(req.fast).to_be(if selected then true else nil)
		expect(req.plan).to_be(if selected then true else nil)
		if selected then expect(req.options.verbosity).to_be("low") end
		expect(app:text(MAIN)).to_be("")
		expect(app:error()).to_be(nil)
	end)
end

test("main side question carries explicit mode opt-outs and cleared model options", function()
	local app = open(true, true)
	local source = table.clone(app:state("chat.session"))
	source.fast, source.plan, source.options = true, true, { verbosity = "high" }
	app:set_state("chat.session", source)
	app:frames(20)
	app:set_state("chat_fast", false)
	app:set_state("chat_plan", false)
	app:set_state("chat_options", {})
	app:frames(20)
	expect(next(app:state("chat_options"))).to_be(nil)
	app:fill(MAIN, "/side turn these modes off")
	app:key("Enter")
	app:frames(50)
	local req = app:state("test_side_request")
	expect(req.model).to_be("claude-code/opus-5.5")
	expect(req.harness).to_be("claude-code")
	expect(req.fast).to_be(false)
	expect(req.plan).to_be(false)
	expect(next(req.options)).to_be(nil)
	expect(app:error()).to_be(nil)
end)

test("main side question keeps drafted model through a saved access downgrade during creation", function()
	local app = open(true, true)
	local source = table.clone(app:state("chat.session"))
	source.access = "full"
	app:set_state("chat.session", source)
	app:frames(20)
	app:set_state("chat_model", "codex/gpt-6.1-mini")
	app:frames(20)
	app:command("change_access_during_create")
	app:fill(MAIN, "/side use current permissions")
	app:key("Enter")
	app:frames(50)
	local req = app:state("test_side_request")
	expect(req.model).to_be("codex/gpt-6.1-mini")
	expect(req.harness).to_be("codex")
	expect(req.access).to_be("supervised")
	expect(app:error()).to_be(nil)
end)

test("main side question carries a deliberate access downgrade over saved Full", function()
	local app = open(true, true)
	local source = table.clone(app:state("chat.session"))
	source.access = "full"
	app:set_state("chat.session", source)
	app:frames(20)
	app:set_state("chat_access", "supervised")
	app:frames(20)
	app:fill(MAIN, "/side use supervised access")
	app:key("Enter")
	app:frames(50)
	expect(app:state("test_side_request").access).to_be("supervised")
	expect(app:error()).to_be(nil)
end)

test("main side question never carries the Full display fallback when source access is unknown", function()
	local app = open(true, true)
	local source = table.clone(app:state("chat.session"))
	source.access = nil
	app:set_state("chat.session", source)
	app:frames(20)
	app:set_state("chat_model", "codex/gpt-6.1-mini")
	-- Unknown source access can leave a previously displayed picker value.
	app:set_state("chat_access", "full")
	app:frames(20)
	app:fill(MAIN, "/side wait for permissions")
	app:key("Enter")
	app:frames(30)
	expect(app:state("test_side_request")).to_be(nil)
	source.access = "supervised"
	app:set_state("chat.session", source)
	app:frames(50)
	local req = app:state("test_side_request")
	expect(req.model).to_be("codex/gpt-6.1-mini")
	expect(req.harness).to_be("codex")
	expect(req.access).to_be("supervised")
	expect(app:error()).to_be(nil)
end)

test("main bare side keeps its drafted model for the main chat", function()
	local app = open(true, true)
	app:set_state("chat_model", "codex/gpt-6.1-mini")
	app:frames(20)
	app:command("main_draft")
	app:fill(MAIN, "/side")
	app:key("Enter")
	app:frames(30)
	expect(app:state("test_side_request")).to_be(nil)
	expect(app:state("chat_lane_model_" .. active(app))).to_be("claude-code/opus-5.5")
	expect(app:state("chat.composer.picks")["chat-1"].model).to_be("codex/gpt-6.1-mini")
	expect(app:has('#main-compose >> role:button "Remove keep.txt"')).to_be(true)
	expect(app:text(MAIN)).to_be("")
	expect(app:error()).to_be(nil)
end)

local function waiting(file: boolean?): (any, string, any)
	local app = open(true)
	local source = table.clone(app:state("chat.session"))
	local loading = table.clone(source)
	loading.access = nil
	app:set_state("chat.session", loading)
	if file then app:command("main_draft") end
	app:frames(20)
	app:fill(MAIN, "/side delayed question")
	app:key("Enter")
	app:frames(30)
	expect(app:state("calls")).never.to_contain("send:")
	return app, active(app), source
end

test("side handoff waits through a panel tab switch and dispatches once on return", function()
	local app, id, source = waiting(true)
	app:click(OPEN)
	app:frames(30)
	expect(active(app)).to_be("side-a")
	app:set_state("chat.session", source)
	app:frames(20)
	app:command("close_lane")
	app:frames(60)
	expect(active(app)).to_be(id)
	local calls = app:state("calls")
	expect(calls).to_contain(`send:{id}:delayed question:fresh`)
	expect(calls).to_contain(`attach:{id}:file:keep.txt@`)
	local _, count = string.gsub(calls, "send:", "")
	expect(count).to_be(1)
	expect(app:error()).to_be(nil)
end)

test("side handoff forgets a pending send when its tab closes", function()
	local app, id, source = waiting()
	-- The fixture keeps the panel mounted at full width even when hidden.
	app:set_state("settings_close_panel_with_last_tab", false)
	app:command("close_lane")
	app:frames(40)
	expect(app:state("chat_lanes_handoff")[id]).to_be(nil)
	app:set_state("chat.session", source)
	app:frames(30)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:error()).to_be(nil)
end)

test("side handoff cancels dispatch while the last tab stays mounted for its exit animation", function()
	local app, id, source = waiting()
	app:set_state("settings_close_panel_with_last_tab", true)
	app:set_state("shell_panel_open", { ["chat-1"] = true })
	app:frames(10)
	app:command("close_lane")
	-- The fixture keeps the panel mounted during its slide. V2 removes its
	-- tab immediately; layouts with an exit animation may retain it until unmount.
	local tabs = app:state("panel_sessions")["chat:chat-1"].tabs
	expect(#tabs <= 1).to_be(true)
	for _, tab in tabs do expect(tab.chat).to_be(id) end
	expect(app:state("chat_lanes_handoff")[id]).to_be(nil)
	app:set_state("chat.session", source)
	app:frames(40)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:error()).to_be(nil)
end)

for _, selected in { false, true } do
	test(`side handoff preserves unknown source modes on manual first send (selected={selected})`, function()
		local app = open(true, true)
		local now = table.clone(app:state("sessions"))
		now.chats = table.clone(now.chats)
		now.chats[1] = table.clone(now.chats[1])
		now.chats[1].harness, now.chats[1].model = "claude-code", "claude-code/opus-5.5"
		app:set_state("sessions", now)
		app:set_state("chat.session", nil)
		app:frames(20)
		app:command("launch_side")
		app:frames(30)
		local id = active(app)
		if selected then
			app:set_state(`chat_lane_fast_{id}`, true)
			app:set_state(`chat_lane_plan_{id}`, true)
		end
		app:fill(BOX, "inherit the source modes")
		app:key("Enter")
		app:frames(40)
		local req = app:state("test_side_request")
		expect(req.session).to_be(id)
		expect(req.fresh).to_be(true)
		expect(req.fast).to_be(if selected then true else nil)
		expect(req.plan).to_be(if selected then true else nil)
		expect(app:error()).to_be(nil)
	end)
end

test("side handoff rejection never rewrites a newer main draft", function()
	local app = open(true, true)
	app:command("no_session")
	app:frames(30)
	app:command("edit_after_rejection")
	app:fill(MAIN, "/side café token")
	app:set_state("chat.composer.atoms", { mention(11) })
	app:key("Enter")
	app:frames(30)
	expect(app:text(MAIN)).to_be("new token")
	local atom = app:state("chat.composer.atoms")[1]
	expect(atom.from).to_be(4)
	expect(atom.data.link).to_be("new-link")
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:error()).to_be(nil)
end)

test("side handoff sends explicit mode opt-outs after inheriting enabled source modes", function()
	local app = open(true, true)
	local source = table.clone(app:state("chat.session"))
	source.fast, source.plan = true, true
	app:set_state("chat.session", source)
	app:frames(20)
	app:command("launch_side")
	app:frames(30)
	local id = active(app)
	expect(app:state(`chat_lane_fast_{id}`)).to_be(true)
	expect(app:state(`chat_lane_plan_{id}`)).to_be(true)
	app:set_state(`chat_lane_fast_{id}`, false)
	app:set_state(`chat_lane_plan_{id}`, false)
	app:fill(BOX, "turn the inherited modes off")
	app:key("Enter")
	app:frames(40)
	local req = app:state("test_side_request")
	expect(req.session).to_be(id)
	expect(req.fast).to_be(false)
	expect(req.plan).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("side handoff waits for compatible access when a model cannot use Auto", function()
	local app, id, source = waiting()
	app:set_state(`chat_lane_model_{id}`, "codex/gpt-6.1")
	source.access = "auto"
	app:set_state("chat.session", source)
	app:frames(40)
	expect(app:state("calls")).never.to_contain("history:")
	expect(app:text(BOX)).to_contain("delayed question")
	app:set_state(`chat_lane_access_{id}`, "supervised")
	app:frames(40)
	expect(app:state("calls")).to_contain(`pick:{id}:codex/gpt-6.1:codex:high:supervised`)
	expect(app:error()).to_be(nil)
end)

test("side handoff blocks automatic and manual sends of source-host files on another device", function()
	local app, id, source = waiting(true)
	app:set_state(`chat_lane_device_{id}`, "box")
	app:frames(20)
	app:set_state("chat.session", source)
	app:frames(40)
	expect(app:state("calls")).never.to_contain("create:")
	expect(app:tree(".side-chat-tab")).to_contain("On another device")
	app:click(BOX)
	app:key("Enter")
	app:frames(20)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:text(BOX)).to_contain("delayed question")
	app:hover('.side-chat-tab >> role:button "keep.txt"')
	app:frames(10)
	app:click('.side-chat-tab >> role:button "Remove keep.txt"')
	app:frames(20)
	expect(app:state("calls")).never.to_contain("send:")
	app:click(BOX)
	app:key("Enter")
	app:frames(40)
	expect(app:state("calls")).to_contain(`send:{id}:delayed question:fresh`)
	expect(app:state("calls")).never.to_contain(`attach:{id}:`)
	expect(app:error()).to_be(nil)
end)

for _, explicit in { false, true } do
	test(`side first send follows source access changes and preserves explicit Full (explicit={explicit})`, function()
		local app = open(true, true)
		local source = table.clone(app:state("chat.session"))
		source.access = "full"
		app:set_state("chat.session", source)
		app:command("launch_side")
		app:frames(30)
		local id = active(app)
		local slot = app:state("panel_sessions")["chat:chat-1"].active
		-- A failed dispatch can publish the child's old inherited config.
		app:set_state(`chat.lane.{slot}.session`, table.clone(source))
		local child = table.clone(source)
		child.id = id
		app:set_state(`chat.lane.{slot}.session`, child)
		source = table.clone(source)
		source.access = "supervised"
		app:set_state("chat.session", source)
		app:frames(30)
		if explicit then app:set_state(`chat_lane_access_{id}`, "full") end
		app:fill(BOX, "use the selected access")
		app:key("Enter")
		app:frames(40)
		local req = app:state("test_side_request")
		expect(req.access).to_be(if explicit then "full" else "supervised")
		expect(app:state("test_side_request_bound")).to_be(true)
		expect(app:error()).to_be(nil)
	end)
end

test("side host files follow the resolved source device when the picker stays untouched", function()
	local app, id = waiting(true)
	local now = table.clone(app:state("sessions"))
	now.chats = table.clone(now.chats)
	now.chats[1] = table.clone(now.chats[1])
	now.chats[1].device = "box"
	app:set_state("sessions", now)
	app:frames(30)
	expect(app:state(`chat_lane_device_{id}`)).to_be("d")
	app:click(BOX)
	app:key("Enter")
	app:frames(30)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:tree(".side-chat-tab")).to_contain("On another device")
	expect(app:text(BOX)).to_contain("delayed question")
	expect(app:error()).to_be(nil)
end)

test("side host files are revalidated after creation resolves to another device", function()
	local app = open(true, true)
	app:command("main_draft")
	app:command("reassign_created_child")
	app:fill(MAIN, "/side keep the source file")
	app:key("Enter")
	app:frames(50)
	local id = active(app)
	expect(app:state("calls")).to_contain(`history:chat-1:{id}:side`)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:text(BOX)).to_contain("keep the source file")
	expect(app:has('.side-chat-tab >> role:button "Remove keep.txt"')).to_be(true)
	expect(app:tree(".side-chat-tab")).to_contain("On another device")
	expect(app:error()).to_be(nil)
end)

test("side host files block retries after the created child changes devices", function()
	local app = open(true, true)
	app:command("main_draft")
	app:command("send_fails")
	app:fill(MAIN, "/side retry with the source file")
	app:key("Enter")
	app:frames(50)
	local id = active(app)
	local now = table.clone(app:state("sessions"))
	now.children = table.clone(now.children)
	for owner, list in now.children do
		local updated = table.clone(list)
		for i, row in updated do
			if row.id == id then
				local child = table.clone(row)
				child.device = "box"
				updated[i] = child
			end
		end
		now.children[owner] = updated
	end
	app:set_state("sessions", now)
	app:set_state("test_send_fails", false)
	app:frames(20)
	app:click(BOX)
	app:key("Enter")
	app:frames(40)
	local _, count = string.gsub(app:state("calls"), "send:", "")
	expect(count).to_be(1)
	expect(app:state("chat_lanes_unsent")[id]).never.to_be(nil)
	expect(app:text(BOX)).to_contain("retry with the source file")
	expect(app:error()).to_be(nil)
end)

for _, explicit in { false, true } do
	test(`side handoff omits stale inherited Full from its overrides (explicit={explicit})`, function()
		local app = open(false, true)
		local slot = app:state("panel_sessions")["chat:chat-1"].active
		local source = table.clone(app:state(`chat.lane.{slot}.session`))
		source.access = "supervised"
		app:set_state(`chat.lane.{slot}.session`, source)
		app:frames(20)
		local seeded = table.clone(app:state("chat_lane_seeded_side-a"))
		seeded.access = if explicit then "supervised" else "full"
		app:set_state("chat_lane_seeded_side-a", seeded)
		app:set_state("chat_lane_access_side-a", "full")
		app:fill(BOX, "/side use the current source")
		app:key("Enter")
		app:frames(40)
		local req = app:state("test_side_request")
		expect(req.access).to_be(if explicit then "full" else "supervised")
		expect(app:error()).to_be(nil)
	end)
end

for _, explicit in { false, true } do
	test(`side first send rechecks inherited access after creation (explicit={explicit})`, function()
		local app = open(true, true)
		local source = table.clone(app:state("chat.session"))
		source.access = if explicit then "supervised" else "full"
		app:set_state("chat.session", source)
		app:command("launch_side")
		app:frames(30)
		local id = active(app)
		if explicit then app:set_state(`chat_lane_access_{id}`, "full") end
		app:command("change_access_during_create")
		app:fill(BOX, "keep permissions current through creation")
		app:key("Enter")
		app:frames(40)
		local req = app:state("test_side_request")
		expect(req.access).to_be(if explicit then "full" else "supervised")
		expect(req._inherit_access).to_be(nil)
		expect(app:error()).to_be(nil)
	end)
end

local function move_created(app: any, id: string, key: string, value: any)
	local now = table.clone(app:state("sessions"))
	now.children = table.clone(now.children)
	for owner, list in now.children do
		local updated = table.clone(list)
		for i, row in updated do
			if row.id == id then
				local child = table.clone(row)
				child[key] = value
				updated[i] = child
			end
		end
		now.children[owner] = updated
	end
	app:set_state("sessions", now)
end

for _, cargo in { false, true } do
	for _, moved in { "device", "project", "parent", "child_kind", "branch", "cwd" } do
		test(`side first send rejects a created child's changed {moved} on retry (ordinary file={cargo})`, function()
			local app = open(true, true)
			app:command("launch_side")
			app:frames(30)
			local id = active(app)
			-- Branch and cwd are checked only when explicitly chosen.
			if moved == "branch" or moved == "cwd" then
				app:set_state(`chat_lane_branch_{id}`, "feature")
				app:frames(20)
			end
			if cargo then
				app:set_state("chat.composer.drafts", { [id] = { cargo = {
					{ id = "ordinary", kind = "file", name = "local.txt", path = "/tmp/local.txt" },
				} } })
			end
			app:command("send_fails")
			app:fill(BOX, "keep the accepted destination")
			app:key("Enter")
			app:frames(40)
			expect(app:state("test_side_request").session).to_be(id)
			move_created(app, id, moved, if moved == "child_kind" then "subagent" else "elsewhere")
			app:set_state("test_send_fails", false)
			app:frames(20)
			app:click(BOX)
			app:key("Enter")
			app:frames(40)
			local _, count = string.gsub(app:state("calls"), "send:", "")
			expect(count).to_be(1)
			expect(app:state("chat_lanes_unsent")[id]).never.to_be(nil)
			expect(app:text(BOX)).to_contain("keep the accepted destination")
			if cargo then expect(app:has('.side-chat-tab >> role:button "Remove local.txt"')).to_be(true) end
			expect(app:error()).to_be(nil)
		end)
	end
end

test("side first send rejects a reassigned created child before text dispatch", function()
	local app = open(true, true)
	app:command("reassign_created_child")
	app:fill(MAIN, "/side keep text on the accepted host")
	app:key("Enter")
	app:frames(40)
	local id = active(app)
	expect(app:state("calls")).to_contain(`history:chat-1:{id}:side`)
	expect(app:state("calls")).never.to_contain("send:")
	expect(app:text(BOX)).to_contain("keep text on the accepted host")
	expect(app:state("chat_lanes_unsent")[id]).never.to_be(nil)
	expect(app:error()).to_be(nil)
end)

for _, explicit in { false, true } do
	test(`side first send keeps its accepted plan when refs arrive before retry (explicit={explicit})`, function()
		local app = open(true, true)
		local now = table.clone(app:state("sessions"))
		now.chats = { table.clone(now.chats[1]) }
		now.chats[1].branch = nil
		app:set_state("sessions", now)
		local source = table.clone(app:state("chat.session"))
		source.branch = nil
		app:set_state("chat.session", source)
		app:command("launch_side")
		app:frames(30)
		local id = active(app)
		local refs_key = `chat_where_refs.lane.{id}`
		app:set_state(refs_key, { key = "p1|d|/proj", state = "loading", list = {} })
		app:set_state(`chat_lane_branch_{id}`, if explicit then "feature" else nil)
		app:frames(10)
		local plan_key = `chat_where_plan.lane.{id}`
		expect(app:state(plan_key)).to_be(nil)
		app:command("send_fails")
		app:fill(BOX, "retry after refs load")
		app:key("Enter")
		app:frames(40)
		local first = app:state("test_side_request")
		expect(first.session).to_be(id)
		expect(app:state(plan_key)).never.to_be(nil)
		app:set_state(refs_key, { key = "p1|d|/proj", state = "ready", list = {
			{ name = "main", current = true }, { name = "feature", worktree = "/proj/newly-resolved" },
		} })
		app:set_state("test_send_fails", false)
		app:frames(20)
		app:click(BOX)
		app:key("Enter")
		app:frames(40)
		local _, count = string.gsub(app:state("calls"), "send:", "")
		expect(count).to_be(2)
		local retry = app:state("test_side_request")
		expect(retry.branch).to_be(first.branch)
		expect(retry.cwd).to_be(first.cwd)
		expect(app:state("chat_lanes_unsent")[id]).to_be(nil)
		expect(app:error()).to_be(nil)
	end)
end
