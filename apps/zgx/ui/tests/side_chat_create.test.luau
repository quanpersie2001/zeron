local BOX = ".side-chat-tab >> role:textbox"
local MAIN = "#main-compose >> role:textbox"

local function open(main: boolean?): any
	local app = mount("lanes_fixture.luau")
	app:resize(1600, 1100)
	app:frames(30)
	if main then app:command("main_composer"); app:frames(30) end
	expect(app:error()).to_be(nil)
	return app
end

local function calls(app: any): string
	return tostring(app:state("calls") or "")
end

local function unsent(app: any): string
	for id in (app:state("chat_lanes_unsent") :: any) or {} do return id end
	return ""
end

local function occurrences(value: string, token: string): number
	local count, at = 0, 1
	while true do
		local first, last = string.find(value, token, at, true)
		if not first then return count end
		count += 1
		at = (last :: number) + 1
	end
end

test("side creation: there is one launcher and closing an unsent tab creates nothing", function()
	local app = open()
	expect(app:has('#session-lanes >> role:button "Side chat"')).to_be(true)
	expect(app:tree()).never.to_contain("Fork chat")
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	app:click('#session-lanes >> role:button "Side chat"')
	app:frames(30)
	local id = unsent(app)
	expect(id).never.to_be("")
	local slot = app:state("panel_sessions")["chat:chat-1"].active
	expect(app:has(`#lane-{slot}`)).to_be(true)
	app:command("close_lane")
	app:frames(30)
	local panel = app:state("panel_sessions")["chat:chat-1"]
	for _, tab in (if panel then panel.tabs else {}) do expect(tab.chat == id).to_be(false) end
	expect(app:has(`#lane-{slot}`)).to_be(false)
	expect(calls(app)).never.to_contain("create:")
	expect(calls(app)).never.to_contain("history:")
end)

test("side creation: launcher moves focus from the main composer to the side composer", function()
	local app = open(true)
	app:click(MAIN)
	expect(app:tree(MAIN)).to_contain("focused")
	app:click('#session-lanes >> role:button "Side chat"')
	app:frames(30)
	expect(app:tree(BOX)).to_contain("focused")
end)

test("side creation: bare side keeps main cargo and does not send or stop a busy main chat", function()
	local app = open(true)
	app:command("main_draft")
	app:command("main_busy")
	app:fill(MAIN, "/side")
	app:key("Enter")
	app:frames(40)
	local id = unsent(app)
	expect(id).never.to_be("")
	expect(calls(app)).never.to_contain("send:")
	expect(calls(app)).never.to_contain("stop:")
	expect(app:state("chat.session").queue[1].id).to_be("main-q")
	expect(calls(app)).never.to_contain("history:")
	expect(app:has('#main-compose >> role:button "Remove keep.txt"')).to_be(true)
	expect(app:tree(BOX)).to_contain("focused")
	app:type(BOX, "the side draft")
	expect(app:text(BOX)).to_contain("the side draft")
end)

test("side creation: no conversation keeps a typed side command and explains why", function()
	local app = open(true)
	app:command("no_session")
	app:frames(30)
	app:fill(MAIN, "/side keep this question")
	app:key("Enter")
	app:frames(30)
	expect(app:text(MAIN)).to_contain("/side keep this question")
	expect(calls(app)).to_contain("toast:")
	expect(calls(app)).never.to_contain("send:")
	expect(calls(app)).never.to_contain("history:")
end)

test("side creation: no conversation preserves Unicode atoms in a refused side question", function()
	local app = open(true)
	app:command("no_session")
	app:frames(30)
	app:click(MAIN)
	app:set_state("chat.composer.text", "/side café token")
	app:set_state("chat.composer.atoms", {
		{ id = "mention", from = 11, to = 16, data = { kind = "chat", label = "token", link = "linked-mention" } },
	})
	app:key("Enter")
	app:frames(30)
	expect(app:text(MAIN)).to_contain("/side café token")
	local atoms = app:state("chat.composer.atoms")
	expect(atoms[1].from).to_be(11)
	expect(atoms[1].to).to_be(16)
	expect(calls(app)).never.to_contain("send:")
	expect(calls(app)).never.to_contain("history:")
	expect(app:error()).to_be(nil)
end)

test("side creation: side text keeps internal newlines and transfers files to its first send", function()
	local app = open(true)
	app:command("main_draft")
	app:fill(MAIN, "/side first line\nsecond line")
	app:key("Enter")
	app:frames(60)
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).never.to_be_nil()
	expect(calls(app)).to_contain(`send:{id}:first line\nsecond line:fresh`)
	expect(calls(app)).to_contain(`attach:{id}:file:keep.txt`)
	expect(calls(app)).never.to_contain("send:chat-1:")
	expect(app:has('#main-compose >> role:button "Remove keep.txt"')).to_be(false)
end)

test("side creation: a failed handed-off send restores shifted Unicode atoms and files in the side composer", function()
	local app = open(true)
	app:command("main_draft")
	app:command("send_fails")
	app:click(MAIN)
	app:set_state("chat.composer.text", "/side café token tail")
	app:set_state("chat.composer.atoms", {
		{ id = "mention", from = 11, to = 16, data = { kind = "chat", label = "token", link = "linked-mention" } },
	})
	app:key("Enter")
	app:frames(60)
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).never.to_be_nil()
	expect(calls(app)).to_contain(`send:{id}:café linked-mention tail:fresh`)
	expect(app:text(BOX)).to_contain("café token tail")
	local atoms = app:state(`chat_lane_atoms_{id}`)
	expect(atoms[1].from).to_be(5)
	expect(atoms[1].to).to_be(10)
	expect(app:has('.side-chat-tab >> role:button "Remove keep.txt"')).to_be(true)
end)

for _, where in { "main", "unsent" } do
	test(`side creation: pasted side question waits for command discovery in {where}`, function()
		local app = open(where == "main")
		local source_tab: string? = nil
		if where == "unsent" then
			app:click('#session-lanes >> role:button "Side chat"')
			app:frames(30)
			source_tab = unsent(app)
		end
		app:command("invocations_wait")
		local reads = occurrences(calls(app), "invocations:")
		app:fill(if where == "main" then MAIN else BOX, "/side câu hỏi")
		app:key("Enter")
		app:frames(30)
		expect(app:text(if where == "main" then MAIN else BOX)).to_contain("/side câu hỏi")
		expect(calls(app)).never.to_contain("history:")
		expect(calls(app)).never.to_contain("send:")
		expect(occurrences(calls(app), "invocations:") > reads).to_be(true)
		expect(calls(app)).to_contain(`invocations:claude-code:{if where == "main" then "chat-1" else "p1"}`)
		local catalogs = table.clone(app:state("chat_invocations") :: any)
		local found = false
		for key, catalog in catalogs do
			if catalog.state == "loading" then
				found = true
				catalogs[key] = { state = "ready", rows = {} }
			end
		end
		expect(found).to_be(true)
		app:set_state("chat_invocations", catalogs)
		app:frames(20)
		expect(app:text(if where == "main" then MAIN else BOX)).to_contain("/side câu hỏi")
		expect(calls(app)).never.to_contain("send:")
		expect(calls(app)).never.to_contain("history:")
		app:key("Enter")
		app:frames(60)
		local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
		expect(id).never.to_be_nil()
		expect(id == source_tab).to_be(false)
		expect(calls(app)).to_contain(`send:{id}:câu hỏi:fresh`)
		expect(calls(app)).never.to_contain("send:chat-1:")
		if source_tab then expect(calls(app)).never.to_contain(`send:{source_tab}:`) end
	end)
end

for _, where in { "main", "unsent" } do
	test(`side creation: a delayed provider side command keeps precedence in {where}`, function()
		local app = open(where == "main")
		local source = "chat-1"
		local box = MAIN
		if where == "unsent" then
			app:click('#session-lanes >> role:button "Side chat"')
			app:frames(30)
			source = unsent(app)
			box = BOX
		else
			app:command("main_draft")
		end
		app:command("invocations_wait")
		app:fill(box, "/side provider question")
		app:key("Enter")
		app:frames(30)
		expect(app:text(box)).to_contain("/side provider question")
		expect(calls(app)).never.to_contain("send:")
		expect(calls(app)).never.to_contain("history:")
		if where == "main" then expect(app:has('#main-compose >> role:button "Remove keep.txt"')).to_be(true) end
		local catalogs = table.clone(app:state("chat_invocations") :: any)
		local found = false
		for key, catalog in catalogs do
			if catalog.state == "loading" then
				found = true
				catalogs[key] = { state = "ready", rows = {
					{ kind = "command", name = "side", label = "/side", detail = "Provider side", link = "[/side](zeron-invoke:side)" },
				} }
			end
		end
		expect(found).to_be(true)
		app:set_state("chat_invocations", catalogs)
		app:frames(20)
		app:key("Enter")
		app:frames(60)
		if where == "main" then
			expect(calls(app)).never.to_contain("history:")
			expect(calls(app)).to_contain(`send:{source}:/side provider question`)
		else
			expect(calls(app)).to_contain(`history:chat-1:{source}:side`)
			expect(calls(app)).to_contain(`send:{source}:/side provider question:fresh`)
			local id = calls(app):match("history:chat%-1:([%w%-]+)")
			expect(id).to_be(source)
		end
	end)

	test(`side creation: explicit Zeron side bypasses delayed discovery in {where}`, function()
		local app = open(where == "main")
		if where == "unsent" then
			app:click('#session-lanes >> role:button "Side chat"')
			app:frames(30)
		end
		app:command("invocations_wait")
		app:fill(if where == "main" then MAIN else BOX, "/zeron:side explicit question")
		app:key("Enter")
		app:frames(60)
		local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
		expect(id).never.to_be_nil()
		expect(calls(app)).to_contain(`send:{id}:explicit question:fresh`)
		expect(calls(app)).never.to_contain("send:chat-1:")
	end)
end

test("side creation: an unavailable command catalog does not enable side in a child thread", function()
	local app = open()
	app:command("child_thread")
	app:click('#session-lanes >> role:button "Open child thread Audit the parser"')
	app:frames(30)
	app:command("invocations_wait")
	app:fill(BOX, "/side still ordinary text")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("send:side-a:/side still ordinary text")
	expect(calls(app)).never.to_contain("history:")
	expect(unsent(app)).to_be("")
end)

test("side creation: an unsent side without an invocation target can still hand off a question", function()
	local app = open()
	app:click('#session-lanes >> role:button "Side chat"')
	app:frames(30)
	local first = unsent(app)
	app:set_state(`chat_lane_project_{first}`, "none")
	app:frames(20)
	app:fill(BOX, "/side no invocation target")
	app:key("Enter")
	app:frames(60)
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).never.to_be_nil()
	expect(id == first).to_be(false)
	expect(calls(app)).to_contain(`send:{id}:no invocation target:fresh`)
	expect(calls(app)).never.to_contain(`send:{first}:`)
	expect(calls(app)).never.to_contain("send:chat-1:")
end)

test("side creation: a loaded agent side command keeps precedence", function()
	local app = open(true)
	app:set_state("chat_invocations", {
		["claude-code|d|chat-1"] = { state = "ready", rows = {
			{ kind = "command", name = "side", label = "/side", detail = "Agent side command", link = "[/side](zeron-invoke:side)" },
		} },
	})
	app:frames(20)
	app:fill(MAIN, "/side agent question")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("send:chat-1:")
	expect(calls(app)).never.to_contain("history:")
	expect(unsent(app)).to_be("")
end)

test("side creation: side remains available with no selected agent", function()
	local app = open(true)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	catalog.models = {}
	app:set_state("chat.catalog", catalog)
	app:frames(20)
	app:fill(MAIN, "/side without an agent catalog")
	app:key("Enter")
	app:frames(60)
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).never.to_be_nil()
	expect(calls(app)).to_contain(`send:{id}:without an agent catalog:fresh`)
	expect(calls(app)).never.to_contain("send:chat-1:")
end)

for _, mention in { false, true } do
	test(`side creation: a handed-off question{if mention then " with a mention" else ""} waits for late models and sends only once`, function()
		local app = open(true)
		local catalog = table.clone(app:state("chat.catalog") :: any)
		local session = table.clone(app:state("chat.session") :: any)
		session.model = nil
		app:set_state("chat.session", session)
		local waiting = table.clone(catalog)
		waiting.models = {}
		app:set_state("chat.catalog", waiting)
		app:frames(20)
		local question = if mention then "café token tail" else "wait for models"
		app:fill(MAIN, "/side " .. question)
		if mention then
			app:set_state("chat.composer.atoms", {
				{ id = "mention", from = 11, to = 16, data = { kind = "chat", label = "token", link = "linked-mention" } },
			})
		end
		app:key("Enter")
		app:frames(30)
		local id = unsent(app)
		expect(id).never.to_be("")
		expect(app:text(BOX)).to_contain(question)
		if mention then
			local atoms = app:state(`chat_lane_atoms_{id}`)
			expect(atoms[1].from).to_be(5)
			expect(atoms[1].to).to_be(10)
		end
		expect(calls(app)).never.to_contain("history:")
		expect(calls(app)).never.to_contain("send:")
		app:set_state("chat.catalog", catalog)
		app:frames(60)
		expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
		local sent = if mention then "café linked-mention tail" else question
		expect(calls(app)).to_contain(`send:{id}:{sent}:fresh`)
		app:set_state("chat.catalog", waiting)
		app:set_state("chat.catalog", catalog)
		app:frames(30)
		local count = 0
		for _ in calls(app):gmatch(`send:{id:gsub("%-", "%%-")}:`) do count += 1 end
		expect(count).to_be(1)
		expect(app:error()).to_be(nil)
	end)
end

test("side creation: a handed-off question stays editable when no models arrive", function()
	local app = open(true)
	local catalog = table.clone(app:state("chat.catalog") :: any)
	local session = table.clone(app:state("chat.session") :: any)
	session.model = nil
	catalog.models = {}
	app:set_state("chat.session", session)
	app:set_state("chat.catalog", catalog)
	app:frames(20)
	app:fill(MAIN, "/side keep waiting")
	app:key("Enter")
	app:frames(60)
	expect(unsent(app)).never.to_be("")
	expect(app:text(BOX)).to_contain("keep waiting")
	app:fill(BOX, "edited while waiting")
	app:frames(30)
	expect(app:text(BOX)).to_contain("edited while waiting")
	expect(app:has('.side-chat-tab >> role:button "Model"')).to_be(true)
	expect(calls(app)).never.to_contain("send:")
	expect(calls(app)).never.to_contain("create:")
	expect(calls(app)).never.to_contain("history:")
	expect(app:error()).to_be(nil)
end)

test("side creation: a handed-off question waits for its source registry row", function()
	local app = open(true)
	local source = app:state("sessions")
	local now = table.clone(source :: any)
	now.chats = {}
	app:set_state("sessions", now)
	app:frames(20)
	app:fill(MAIN, "/side use the open source")
	app:key("Enter")
	app:frames(60)
	local pending = unsent(app)
	expect(pending).never.to_be("")
	expect(calls(app)).never.to_contain("send:")
	local handoff = app:state("chat_lanes_handoff")[pending]
	expect(if handoff then handoff.text else app:state(`chat_lane_draft_{pending}`)).to_be("use the open source")
	app:set_state("sessions", source)
	app:frames(60)
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).to_be(pending)
	expect(calls(app)).to_contain(`send:{id}:use the open source:fresh`)
	expect(calls(app)).to_contain("history_device:d")
	expect(calls(app)).to_contain(`pick:{id}:claude-code/opus-5.5:claude-code:high:supervised`)
	app:frames(60)
	local count = 0
	for _ in calls(app):gmatch(`send:{id:gsub("%-", "%%-")}:`) do count += 1 end
	expect(count).to_be(1)
	expect(calls(app)).never.to_contain("send:chat-1:")
	expect(app:error()).to_be(nil)
end)

for _, question in { "/settings", "/side x" } do
	test(`side creation: handed-off {question} is sent as question text`, function()
		local app = open(true)
		app:fill(MAIN, `/side {question}`)
		if question == "/settings" then expect(app:has("role:option")).to_be(true) end
		if app:has("role:option") then app:key("Escape") end
		app:key("Enter")
		app:frames(60)
		local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
		expect(id).never.to_be_nil()
		expect(calls(app)).to_contain(`send:{id}:{question}:fresh`)
		expect(calls(app)).never.to_contain("send:chat-1:")
		local count = 0
		for _, tab in app:state("panel_sessions")["chat:chat-1"].tabs do
			if tab.kind == "side_chat" then count += 1 end
		end
		expect(count).to_be(1)
		expect(app:has(".side-chat-tab")).to_be(true)
	end)
end

test("side creation: a manual retry after a handed-off failure recognizes Zeron commands again", function()
	local app = open(true)
	app:command("send_fails")
	app:fill(MAIN, "/side /settings")
	expect(app:has("role:option")).to_be(true)
	if app:has("role:option") then app:key("Escape") end
	app:key("Enter")
	app:frames(60)
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).never.to_be_nil()
	expect(calls(app)).to_contain(`send:{id}:/settings:fresh`)
	expect(app:text(BOX)).to_contain("/settings")
	expect(app:state("shell_route_path")).to_be("/session/chat-1")
	app:click(BOX)
	if app:has("role:option") then app:key("Escape") end
	app:key("Enter")
	app:frames(30)
	expect(app:state("shell_route_path")).to_be("/settings/general")
	local count = 0
	for _ in calls(app):gmatch(`send:{id:gsub("%-", "%%-")}:`) do count += 1 end
	expect(count).to_be(1)
end)

test("side creation: a side of a side stays beside it and reads that side's history", function()
	local app = open()
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	app:type(BOX, "/side compare this")
	app:key("Enter")
	app:frames(60)
	local id = calls(app):match("history:side%-a:([%w%-]+)") :: string
	expect(id).never.to_be_nil()
	expect(calls(app)).to_contain(`owner:{id}:chat-1`)
	expect(calls(app)).never.to_contain("create:")
	expect(calls(app)).to_contain(`send:{id}:compare this:fresh`)
end)

test("side creation: an unsent side's side preserves both owner and source", function()
	local app = open()
	app:command("launch_side")
	app:frames(30)
	local first = unsent(app)
	app:type(BOX, "/side")
	app:key("Enter")
	app:frames(30)
	local count = 0
	for id, owner in app:state("chat_lanes_unsent") do
		count += 1
		expect(owner).to_be("chat-1")
		expect(app:state("chat_lanes_sources")[id]).to_be("chat-1")
	end
	expect(count).to_be(2)
	expect(first).never.to_be("")
	expect(calls(app)).never.to_contain("history:")
end)

test("side creation: child threads treat typed side as text and offer no side command", function()
	local app = open()
	app:command("child_thread")
	app:click('#session-lanes >> role:button "Open child thread Audit the parser"')
	app:frames(30)
	app:fill(BOX, "/si")
	app:frames(30)
	expect(app:state("chat_invocations")["codex|d|side-a"].state).to_be("ready")
	expect(app:has('role:option "/side"')).to_be(false)
	app:fill(BOX, "/side x")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("send:side-a:/side x")
	expect(unsent(app)).to_be("")
	app:scroll('.side-chat-tab >> #transcript', -10000)
	app:frames(12)
	app:hover('.side-chat-tab >> "This is side-a"')
	app:frames(20)
	expect(app:has('.side-chat-tab >> role:button "Add to chat"')).to_be(false)
end)

test("side creation: another device or project starts empty and explains the live choice", function()
	local app = open()
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:set_state(`chat_lane_project_{id}`, "p2")
	app:frames(20)
	expect(app:tree(".side-chat-tab >> .lane-context")).to_contain("Starts empty: it works in another project.")
	app:set_state(`chat_lane_device_{id}`, "box")
	app:frames(20)
	expect(app:tree(".side-chat-tab >> .lane-context")).to_contain("Starts empty: it runs on another computer.")
	app:type(BOX, "elsewhere")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain(`create:chat-1:{id}`)
	expect(calls(app)).never.to_contain("history:")
end)

for _, move in { "same", "checkout", "device", "project" } do
	test(`side creation: a Cloud source keeps its host for local-backed projects unless moved ({move})`, function()
		local app = open()
		local now = table.clone(app:state("sessions"))
		local source = table.clone(app:state("chat.session"))
		source.device, source.branch, source.cwd = "cloud-1", "cloud-only", "/machine/atlas"
		now.chats = { table.clone(now.chats[1]) }
		now.chats[1].device, now.chats[1].branch, now.chats[1].cwd = source.device, source.branch, source.cwd
		app:set_state("sessions", now)
		app:set_state("chat.session", source)
		app:command("launch_side")
		app:frames(30)
		local id = unsent(app)
		expect(app:state(`chat_lane_device_{id}`)).to_be("cloud-1")
		expect(app:state(`chat_lane_branch_{id}`)).to_be("cloud-only")
		if move ~= "same" then
			app:set_state(`chat_lane_{move}_{id}`, if move == "device" then "d" elseif move == "project" then "p2" else "worktree")
			app:frames(20)
		end
		local moved = move == "device" or move == "project"
		expect(app:tree(".side-chat-tab >> .lane-context")).to_contain(if moved then "Starts empty" else "This side chat knows what's in Parent.")
		app:fill(BOX, "check the host")
		app:key("Enter")
		app:frames(30)
		if moved then
			local project = if move == "device" then "p1" else "p2"
			local cwd = if move == "device" then "/proj" else "/zephyr"
			expect(calls(app)).to_contain(`place:{id}:{project}:d:main:{cwd}:`)
			expect(calls(app)).never.to_contain("history:")
		else
			expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
			expect(calls(app)).to_contain("history_device:cloud-1")
			if move == "same" then expect(calls(app)).never.to_contain(`place:{id}:`) end
			expect(calls(app)).never.to_contain("/proj")
			expect(calls(app)).never.to_contain("create:")
		end
		expect(calls(app)).to_contain(`send:{id}:check the host:fresh`)
		expect(app:error()).to_be(nil)
	end)
end

for _, move in { "project", "device" } do
	test(`side creation: a lost history reply cannot turn the same id into an empty chat on another {move}`, function()
		local app = open()
		app:command("create_hold")
		app:command("launch_side")
		app:frames(30)
		local id = unsent(app)
		app:fill(BOX, "retry safely")
		app:key("Enter")
		app:frames(10)
		app:command("create_fail")
		app:frames(20)
		expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
		app:set_state(`chat_lane_{move}_{id}`, if move == "project" then "p2" else "box")
		app:frames(20)
		app:key("Enter")
		app:frames(30)
		expect(calls(app)).never.to_contain("create:")
		expect(calls(app)).never.to_contain("send:")
		expect(unsent(app)).to_be(id)
		expect(app:text(BOX)).to_contain("retry safely")
		expect(app:tree(".side-chat-tab")).to_contain("Switch back to retry")
		app:set_state(`chat_lane_device_{id}`, "d")
		app:set_state(`chat_lane_project_{id}`, "p1")
		app:frames(20)
		app:key("Enter")
		app:frames(30)
		expect(calls(app)).to_contain(`send:{id}:retry safely:fresh`)
		expect(app:error()).to_be(nil)
	end)
end

for _, failure in { "offline", "missing" } do
	test(`side creation: a definitive {failure} failure allows a changed destination`, function()
		local app = open()
		app:command("create_hold")
		app:command("launch_side")
		app:frames(30)
		local id = unsent(app)
		if failure == "missing" then
			app:set_state(`chat_lane_project_{id}`, "p2")
			app:frames(20)
		end
		app:fill(BOX, "keep this draft on retry")
		app:key("Enter")
		app:frames(10)
		local first = if failure == "missing" then `create:chat-1:{id}` else `history:chat-1:{id}:side`
		expect(occurrences(calls(app), first)).to_be(1)
		expect(app:state(`chat_where_plan.lane.{id}`)).never.to_be(nil)
		app:set_state("test_create_failure", failure)
		app:command("create_fail")
		app:frames(20)
		expect(app:state("chat_lanes_attempts")[id]).to_be(nil)
		expect(app:state(`chat_where_plan.lane.{id}`)).to_be(nil)
		expect(app:text(BOX)).to_contain("keep this draft on retry")
		app:set_state(`chat_lane_project_{id}`, if failure == "missing" then "p1" else "p2")
		app:frames(20)
		app:click(BOX)
		app:key("Enter")
		app:frames(30)
		local second = if failure == "missing" then `history:chat-1:{id}:side` else `create:chat-1:{id}`
		expect(occurrences(calls(app), first)).to_be(1)
		expect(occurrences(calls(app), second)).to_be(1)
		expect(occurrences(calls(app), `send:{id}:keep this draft on retry:fresh`)).to_be(1)
		expect(app:state("chat_lanes_unsent")[id]).to_be(nil)
		expect(app:error()).to_be(nil)
	end)
end

test("side creation: a definitive retry failure cannot unlock a previous lost ACK", function()
	local app = open()
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:fill(BOX, "keep the uncertain draft")
	for _, failure in { "timed out", "offline" } do
		app:command("create_hold")
		app:click(BOX)
		app:key("Enter")
		app:frames(10)
		app:set_state("test_create_failure", failure)
		app:command("create_fail")
		app:frames(20)
	end
	expect(occurrences(calls(app), `history:chat-1:{id}:side`)).to_be(2)
	app:set_state(`chat_lane_project_{id}`, "p2")
	app:frames(20)
	app:click(BOX)
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).never.to_contain("create:")
	expect(calls(app)).never.to_contain("send:")
	expect(app:tree(".side-chat-tab")).to_contain("Switch back to retry")
	expect(app:text(BOX)).to_contain("keep the uncertain draft")
	expect(app:error()).to_be(nil)
end)

test("side creation: an empty creation can retry at the same destination", function()
	local app = open()
	app:command("create_hold")
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:set_state(`chat_lane_project_{id}`, "p2")
	app:frames(20)
	app:fill(BOX, "retry empty")
	app:key("Enter")
	app:frames(10)
	app:command("create_fail")
	app:frames(20)
	expect(app:text(BOX)).to_contain("retry empty")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain(`place:{id}:p2:d:main:/zephyr:`)
	expect(calls(app)).never.to_contain("history:")
	expect(calls(app)).to_contain(`send:{id}:retry empty:fresh`)
	expect(app:error()).to_be(nil)
end)

test("side creation: retrying a failed creation uses the same id and keeps the draft", function()
	local app = open()
	app:command("create_hold")
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:type(BOX, "retry this")
	app:key("Enter")
	app:frames(10)
	app:command("create_fail")
	app:frames(20)
	expect(app:has('"Couldn\'t create the side chat."')).to_be(true)
	expect(app:has('"nope"')).to_be(false)
	expect(app:state("chat_lanes_sources")[id]).to_be("chat-1")
	expect(app:text(BOX)).to_contain("retry this")
	app:key("Enter")
	app:frames(30)
	local count = 0
	for _ in calls(app):gmatch(`history:chat%-1:{id:gsub("%-", "%%-")}`) do count += 1 end
	expect(count).to_be(2)
	expect(calls(app)).to_contain(`send:{id}:retry this:fresh`)
end)

test("side creation: a new worktree on the same project and device still takes history", function()
	local app = open()
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:set_state(`chat_lane_checkout_{id}`, "worktree")
	app:set_state(`chat_lane_branch_{id}`, "feature")
	app:frames(20)
	expect(app:tree(".side-chat-tab >> .lane-context")).to_contain("This side chat knows what's in Parent.")
	app:type(BOX, "in this worktree")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
	expect(calls(app)).never.to_contain("create:")
	expect(calls(app)).to_contain(`pick:{id}:claude-code/opus-5.5:claude-code:high:supervised:worktree`)
end)

test("side creation: Add to chat keeps the main draft and files and never sends", function()
	local app = open(true)
	app:command("main_draft")
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	app:scroll('.side-chat-tab >> #transcript', -10000)
	app:frames(12)
	app:hover('.side-chat-tab >> "This is side-a"')
	app:frames(20)
	app:click('.side-chat-tab >> role:button "Add to chat"')
	app:frames(20)
	expect(app:text(MAIN)).to_contain("keep this draft")
	expect(app:has('#main-compose >> role:button "Remove keep.txt"')).to_be(true)
	expect(app:tree("#main-compose")).to_contain("This is side-a")
	expect(calls(app)).never.to_contain("send:")
end)

local PASSAGE = '.side-chat-tab >> "This is side-a"'
local TRANSCRIPT = '.side-chat-tab >> #transcript'

local function select_side_passage(app: any)
	local x, y, w, h = app:tree(PASSAGE):match(" ([%-%d%.]+),([%-%d%.]+) ([%d%.]+)x([%d%.]+)")
	local rect = { x = tonumber(x), y = tonumber(y), w = tonumber(w), h = tonumber(h) }
	app:set_state("test_side_selection", { text = "This is side-a", top = rect, bottom = rect })
end

for _, role in { "child_thread", "explicit_side" } do
	test(`side creation: transcript actions follow late registry role {role} without remounting`, function()
		local app = open(true)
		app:command("main_draft")
		app:command("children_missing")
		app:command("side_selection_stub")
		app:set_state("panel_sessions", {
			["chat:chat-1"] = {
				tabs = { { id = "saved-side", kind = "side_chat", chat = "side-a", title = "" } },
				active = "saved-side",
				visited = { "saved-side" },
			},
		})
		app:frames(30)
		local mounted = app:tree(TRANSCRIPT):match("@(%d+)")
		expect(mounted).never.to_be_nil()
		app:hover(PASSAGE)
		app:frames(20)
		expect(app:has('.side-chat-tab >> role:button "Add to chat"')).to_be(false)
		select_side_passage(app)
		app:right_click(PASSAGE)
		app:frames(10)
		local rail = app:has('role:menuitem "Add to chat"')
		expect(app:has('role:menuitem "Ask in side chat"')).to_be(false)
		expect(rail or app:has('role:menuitem "Mention"')).to_be(true)
		if rail then expect(app:has('role:menuitem "Add to chat"')).to_be(true) end
		app:key("Escape")
		app:command(role)
		app:frames(30)
		expect(app:tree(TRANSCRIPT):match("@(%d+)")).to_be(mounted)
		app:hover(PASSAGE)
		app:frames(20)
		local allowed = role == "explicit_side"
		expect(app:has('.side-chat-tab >> role:button "Add to chat"')).to_be(allowed)
		if allowed then
			app:click('.side-chat-tab >> role:button "Add to chat"')
			app:frames(20)
			expect(app:text(MAIN)).to_contain("keep this draft")
			expect(app:tree("#main-compose")).to_contain("This is side-a")
			if rail then
				app:set_state("panel.full_focus", "side")
				app:frames(10)
			end
		end
		select_side_passage(app)
		app:drag(PASSAGE, TRANSCRIPT)
		app:frames(12)
		if rail then
			expect(app:has('role:button "Ask in side chat"')).to_be(allowed)
			expect(app:has('role:button "Add to chat"')).to_be(true)
		end
		select_side_passage(app)
		app:right_click(PASSAGE)
		app:frames(10)
		if rail then
			expect(app:has('role:menuitem "Ask in side chat"')).to_be(allowed)
			expect(app:has('role:menuitem "Add to chat"')).to_be(true)
		end
		expect(app:error()).to_be(nil)
	end)
end

for _, empty in { false, true } do
	test(`side creation: a promoted side keeps its top-level owner on the {if empty then "empty" else "history"} path`, function()
		local app = open()
		app:command("promote_side")
		app:frames(30)
		app:click('#session-lanes >> role:button "Side chat"')
		app:frames(30)
		local id = unsent(app)
		expect(app:state("chat_lanes_unsent")[id]).to_be("chat-1")
		expect(app:state("chat_lanes_sources")[id]).to_be("side-a")
		expect(app:state("panel_sessions")["chat:side-a"].active).never.to_be(nil)
		if empty then app:set_state(`chat_lane_device_{id}`, "box"); app:frames(20) end
		app:fill(BOX, "beside the promoted side")
		app:key("Enter")
		app:frames(40)
		expect(calls(app)).to_contain(if empty then `create:chat-1:{id}` else `owner:{id}:chat-1`)
		if not empty then expect(calls(app)).to_contain(`history:side-a:{id}:side`) end
		expect(app:error()).to_be(nil)
	end)
end

test("side creation: a main child thread hides live launchers and the panel shortcut", function()
	local app = open()
	app:command("promote_side")
	app:frames(30)
	expect(app:has('#session-lanes >> role:button "Side chat"')).to_be(true)
	app:command("child_thread")
	app:frames(30)
	expect(app:has('#session-lanes >> role:button "Side chat"')).to_be(false)
	expect(app:has("#panel-open-side-chat")).to_be(false)
	app:key("s")
	app:frames(20)
	expect(unsent(app)).to_be("")
	expect(calls(app)).never.to_contain("history:")
	app:command("explicit_side")
	app:frames(20)
	expect(app:has('#session-lanes >> role:button "Side chat"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("side creation: a saved tab with an unknown role keeps a typed side question", function()
	local app = open()
	app:command("children_missing")
	app:set_state("panel_sessions", {
		["chat:chat-1"] = {
			tabs = { { id = "saved-side", kind = "side_chat", chat = "side-a", title = "" } },
			active = "saved-side", visited = { "saved-side" },
		},
	})
	app:frames(30)
	app:fill(BOX, "/side keep until the role arrives")
	app:key("Enter")
	app:frames(30)
	expect(app:text(BOX)).to_contain("/side keep until the role arrives")
	expect(calls(app)).never.to_contain("send:")
	expect(unsent(app)).to_be("")
	app:command("explicit_side")
	app:frames(20)
	app:click(BOX)
	if app:has("role:option") then app:key("Escape") end
	app:key("Enter")
	app:frames(40)
	expect(calls(app)).to_contain("history:side-a:")
	expect(app:error()).to_be(nil)
end)

test("side creation: failed creation merges a newer Unicode draft and removes its optimistic message", function()
	local app = open()
	app:command("create_hold")
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	local slot = app:state("panel_sessions")["chat:chat-1"].active
	app:fill(BOX, "failed token")
	app:set_state(`chat_lane_quotes_{id}`, { old = "old quote" })
	app:set_state("chat.composer.drafts", { [id] = { cargo = { { id = "old-file", kind = "file", name = "old.txt", path = "/tmp/old.txt", on_host = true } } } })
	app:set_state(`chat_lane_atoms_{id}`, { { id = "old", from = 7, to = 12, data = { kind = "chat", label = "token", link = "old-chat" } } })
	app:key("Enter")
	app:frames(10)
	app:fill(BOX, "café token")
	app:set_state(`chat_lane_quotes_{id}`, { new = "new quote" })
	app:set_state("chat.composer.drafts", { [id] = { cargo = { { id = "new-file", kind = "file", name = "new.txt", path = "/tmp/new.txt", on_host = true } } } })
	app:set_state(`chat_lane_atoms_{id}`, { { id = "new", from = 5, to = 10, data = { kind = "chat", label = "token", link = "new-chat" } } })
	app:command("create_fail")
	app:frames(20)
	expect(app:text(BOX)).to_contain("failed token\n\ncafé token")
	local entries = app:state(`chat_lane_atoms_{id}`)
	expect(entries[1].from).to_be(7)
	expect(entries[2].from).to_be(19)
	expect(entries[2].to).to_be(24)
	expect(app:state(`chat_lane_quotes_{id}`).old).to_be("old quote")
	expect(app:state(`chat_lane_quotes_{id}`).new).to_be("new quote")
	expect(app:has('.side-chat-tab >> role:button "Remove old.txt"')).to_be(true)
	expect(app:has('.side-chat-tab >> role:button "Remove new.txt"')).to_be(true)
	for _, message in app:state(`chat.lane.{slot}.messages`) do expect(message.waiting).never.to_be("sending") end
	expect(app:has('"Couldn\'t create the side chat."')).to_be(true)
	expect(app:error()).to_be(nil)
end)

for _, change in { "text", "atoms", "quotes", "cargo" } do
	test(`side creation: changing {change} cancels a waiting handoff before models arrive`, function()
		local app = open(true)
		local catalog = table.clone(app:state("chat.catalog"))
		local session = table.clone(app:state("chat.session"))
		session.model = nil
		local waiting = table.clone(catalog)
		waiting.models = {}
		app:set_state("chat.session", session)
		app:set_state("chat.catalog", waiting)
		app:frames(20)
		app:fill(MAIN, "/side original question")
		app:key("Enter")
		app:frames(30)
		local id = unsent(app)
		if change == "text" then app:fill(BOX, "edited question")
		elseif change == "atoms" then app:set_state(`chat_lane_atoms_{id}`, { { id = "edit", from = 0, to = 8, data = { kind = "chat", label = "original", link = "other-chat" } } })
		elseif change == "quotes" then app:set_state(`chat_lane_quotes_{id}`, { quote = "new quote" })
		else
			local drafts = table.clone(app:state("chat.composer.drafts") or {})
			drafts[id] = { text = "", cargo = { { id = "new-file", kind = "file", name = "later.txt", path = "/tmp/later.txt", on_host = true } } }
			app:set_state("chat.composer.drafts", drafts)
		end
		app:frames(20)
		app:set_state("chat.catalog", catalog)
		app:frames(50)
		expect(calls(app)).never.to_contain("history:")
		expect(calls(app)).never.to_contain("send:")
		expect(app:text(BOX)).to_contain(if change == "text" then "edited question" else "original question")
		expect(app:error()).to_be(nil)
	end)
end

for _, automatic in { false, true } do
	test(`side creation: registry-only permissions {if automatic then "wait for the source" else "are omitted on manual send"}`, function()
		local app = open(true)
		local source = app:state("chat.session")
		local now = table.clone(app:state("sessions"))
		now.chats = table.clone(now.chats)
		now.chats[1] = table.clone(now.chats[1])
		now.chats[1].harness, now.chats[1].model = "claude-code", "claude-code/opus-5.5"
		app:set_state("sessions", now)
		app:set_state("chat.session", nil)
		app:frames(20)
		if automatic then
			app:fill(MAIN, "/side wait for permissions")
			app:key("Enter")
		else app:command("launch_side") end
		app:frames(30)
		local id = unsent(app)
		expect(id).never.to_be("")
		expect(app:state(`chat_lane_access_{id}`)).to_be(nil)
		expect(calls(app)).never.to_contain("history:")
		if automatic then
			app:set_state("chat.session", source)
		else
			app:fill(BOX, "send with inherited permissions")
			app:key("Enter")
		end
		app:frames(50)
		expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
		expect(calls(app)).to_contain(if automatic then `pick:{id}:claude-code/opus-5.5:claude-code:high:supervised` else `pick:{id}:claude-code/opus-5.5:claude-code::`)
		expect(app:error()).to_be(nil)
	end)
end

for _, origin in { "main", "lane", "command" } do
	test(`side creation: a promoted side opens {origin} side commands in the visible page panel`, function()
		local app = open(origin == "main")
		app:command("promote_side")
		app:frames(30)
		expect(app:state("route_session")).to_be("side-a")
		if origin == "lane" then
			app:set_state("panel_sessions", {
				["chat:side-a"] = { tabs = { { id = "promoted-tab", kind = "side_chat", chat = "side-a", title = "Looking at the tests" } }, active = "promoted-tab", visited = { "promoted-tab" } },
			})
			app:frames(30)
		end
		if origin == "command" then app:command("launch_side")
		else
			app:fill(if origin == "main" then MAIN else BOX, "/side visible question")
			app:key("Enter")
		end
		app:frames(60)
		local panel = app:state("panel_sessions")["chat:side-a"]
		local tab: any = nil
		for _, item in panel.tabs do if item.id == panel.active then tab = item end end
		expect(tab).never.to_be(nil)
		expect(app:has(`#lane-{tab.id}`)).to_be(true)
		if origin == "command" then
			expect(app:state("chat_lanes_unsent")[tab.chat]).to_be("chat-1")
			expect(app:state("chat_lanes_sources")[tab.chat]).to_be("side-a")
		else
			expect(calls(app)).to_contain(`owner:{tab.chat}:chat-1`)
			expect(calls(app)).to_contain(`history:side-a:{tab.chat}:side`)
			local count = 0
			for _ in calls(app):gmatch(`send:{tab.chat:gsub("%-", "%%-")}:visible question:fresh`) do count += 1 end
			expect(count).to_be(1)
		end
		expect(app:error()).to_be(nil)
	end)
end

for _, moved in { "device", "project" } do
	for _, automatic in { false, true } do
		test(`side creation: unknown access on another {moved} {if automatic then "waits for handoff" else "is omitted on manual send"}`, function()
			local app = open(true)
			local source = table.clone(app:state("chat.session"))
			local loading = table.clone(source)
			loading.access = nil
			app:set_state("chat.session", loading)
			app:frames(20)
			if automatic then
				app:fill(MAIN, "/side moved question")
				app:key("Enter")
			else app:command("launch_side") end
			app:frames(30)
			local id = unsent(app)
			app:set_state(`chat_lane_{moved}_{id}`, if moved == "device" then "box" else "p2")
			app:frames(30)
			expect(calls(app)).never.to_contain("create:")
			expect(calls(app)).never.to_contain("send:")
			if automatic then app:set_state("chat.session", source)
			else
				app:fill(BOX, "moved question")
				app:key("Enter")
			end
			app:frames(50)
			expect(calls(app)).to_contain(`create:chat-1:{id}`)
			expect(calls(app)).to_contain(`pick:{id}:claude-code/opus-5.5:claude-code:high:{if automatic then "supervised" else ""}`)
			expect(calls(app)).never.to_contain(`pick:{id}:claude-code/opus-5.5:claude-code:high:full`)
			expect(app:error()).to_be(nil)
		end)
	end
end

for _, chosen in { "none", "access", "model" } do
	test(`side creation: loading display defaults cannot seed a handoff{if chosen ~= "none" then ` with user-selected {chosen}` else ""}`, function()
		local app = open(true)
		local source = table.clone(app:state("chat.session"))
		source.configured, source.harness, source.model, source.effort, source.access = true, "codex", "codex/gpt-6.1", "medium", "supervised"
		app:set_state("chat.session", { id = "chat-1", state = "loading", configured = false, harness = "claude-code", model = "claude-code/opus-5.5", access = "full", project = "p1", device = "d" })
		app:frames(20)
		app:fill(MAIN, "/side wait for real config")
		app:key("Enter")
		app:frames(30)
		local id = unsent(app)
		local panel = app:state("panel_sessions")["chat:chat-1"]
		app:set_state(`chat.lane.{panel.active}.session`, { id = id, state = "loading", configured = false, harness = "claude-code", access = "full" })
		app:frames(30)
		expect(app:state(`chat_lane_access_{id}`)).to_be(nil)
		expect(app:state(`chat_lane_model_{id}`)).to_be(nil)
		expect(calls(app)).never.to_contain("history:")
		expect(calls(app)).never.to_contain("send:")
		if chosen == "access" then app:set_state(`chat_lane_access_{id}`, "edits")
		elseif chosen == "model" then app:set_state(`chat_lane_model_{id}`, "codex/gpt-6.1-mini") end
		app:set_state("chat.session", source)
		app:frames(60)
		expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
		expect(calls(app)).to_contain(`pick:{id}:{if chosen == "model" then "codex/gpt-6.1-mini" else "codex/gpt-6.1"}:codex:medium:{if chosen == "access" then "edits" else "supervised"}`)
		expect(calls(app)).to_contain(`send:{id}:wait for real config:fresh`)
		expect(app:error()).to_be(nil)
	end)
end

for _, moved in { "device", "project", "same" } do
	test(`side creation: a missing registry compares the open source's {moved} place`, function()
		local app = open()
		app:command(`send_without_registry_{moved}`)
		app:frames(40)
		if moved == "same" then
			expect(calls(app)).to_contain("history:chat-1:")
			expect(calls(app)).never.to_contain("create:")
		else
			expect(calls(app)).to_contain("create:chat-1:")
			expect(calls(app)).never.to_contain("history:")
		end
		expect(calls(app)).to_contain(":before registry:fresh")
		expect(app:error()).to_be(nil)
	end)
end

test("side creation: reopening a saved tab preserves user selections and its seed", function()
	local app = open()
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	expect(app:state("chat_lane_seeded_side-a").model).to_be("codex/gpt-6.1")
	expect(app:state("chat_lane_seeded_side-a").effort).to_be("medium")
	expect(app:state("chat_lane_seeded_side-a").access).to_be("edits")
	app:set_state("chat_lane_model_side-a", "codex/gpt-6.1-mini")
	app:set_state("chat_lane_effort_side-a", "high")
	app:set_state("chat_lane_access_side-a", "supervised")
	app:frames(30)
	app:command("close_lane")
	app:frames(30)
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	expect(app:state("chat_lane_model_side-a")).to_be("codex/gpt-6.1-mini")
	expect(app:state("chat_lane_effort_side-a")).to_be("high")
	expect(app:state("chat_lane_access_side-a")).to_be("supervised")
	expect(app:state("chat_lane_seeded_side-a").model).to_be("codex/gpt-6.1")
	expect(app:state("chat_lane_seeded_side-a").effort).to_be("medium")
	expect(app:state("chat_lane_seeded_side-a").access).to_be("edits")
	app:fill(BOX, "keep my selections")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("pick:side-a:codex/gpt-6.1-mini:codex:high:supervised")
	expect(app:error()).to_be(nil)
end)

test("side creation: an existing tab's display fallback yields to its configured access", function()
	local app = open()
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	local slot = app:state("panel_sessions")["chat:chat-1"].active
	local source = table.clone(app:state(`chat.lane.{slot}.session`))
	local loading = table.clone(source)
	loading.configured, loading.access = false, "full"
	app:set_state(`chat.lane.{slot}.session`, loading)
	app:frames(120)
	expect(app:has('.side-chat-tab >> role:button "Access" >> "Full access"')).to_be(true)
	source.access = "supervised"
	app:set_state(`chat.lane.{slot}.session`, source)
	app:frames(120)
	expect(app:has('.side-chat-tab >> role:button "Access" >> "Supervised"')).to_be(true)
	app:fill(BOX, "keep the configured access")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("pick:side-a:codex/gpt-6.1:codex:medium:supervised")
	expect(app:error()).to_be(nil)
end)

test("side creation: a promoted child thread sends slash side as ordinary text", function()
	local app = open(true)
	app:command("promote_side")
	app:command("child_thread")
	app:frames(30)
	app:fill(MAIN, "/side ordinary text")
	app:key("Enter")
	app:frames(40)
	expect(calls(app)).to_contain("send:side-a:/side ordinary text")
	expect(calls(app)).never.to_contain("history:")
	expect(unsent(app)).to_be("")
	expect(app:error()).to_be(nil)
end)

for _, choice in { "inherited", "source", "child" } do
	test(`side creation: an unmounted source leaves authoritative child access with {choice} picker intent`, function()
		local app = open()
		app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
		app:frames(30)
		local slot = app:state("panel_sessions")["chat:chat-1"].active
		local source = table.clone(app:state(`chat.lane.{slot}.session`))
		source.access = if choice == "source" then "supervised" else "full"
		app:set_state(`chat.lane.{slot}.session`, source)
		app:frames(20)
		-- A live source picker choice must survive its handoff as an override.
		if choice == "source" then app:set_state("chat_lane_access_side-a", "full") end
		app:fill(BOX, "/side")
		app:key("Enter")
		app:frames(30)
		local id = unsent(app)
		expect(app:state(`chat_lane_access_{id}`)).to_be("full")
		if choice == "child" then
			source.access = "supervised"
			app:set_state(`chat.lane.{slot}.session`, source)
			app:frames(20)
			app:set_state(`chat_lane_access_{id}`, "full")
		end
		app:hover('#panel-strip >> role:tab "Looking at the tests"')
		app:click('#panel-strip >> role:button "Close Tab"')
		-- The fixture watch stub does not publish the production unwatch's nil.
		app:set_state(`chat.lane.{slot}.session`, nil)
		app:frames(30)
		expect(app:has('#panel-strip >> role:tab "Looking at the tests"')).to_be(false)
		expect(app:state(`chat_lane_access_{id}`)).to_be("full")
		-- The source can now be downgraded elsewhere; only the newly inherited
		-- child config knows its access. A cached Full must not override it.
		app:fill(BOX, "use the authoritative child permission")
		app:key("Enter")
		app:frames(30)
		expect(calls(app)).to_contain(`history:side-a:{id}:side`)
		expect(calls(app)).to_contain(`send:{id}:use the authoritative child permission:fresh`)
		expect(calls(app)).to_contain(`pick:{id}:codex/gpt-6.1:codex:medium:{if choice == "inherited" then "" else "full"},`)
		expect(app:error()).to_be(nil)
	end)
end

for _, manual in { false, true } do
	test(`side creation: losing a configured source preserves {if manual then "chosen" else "inherited"} permissions and effort`, function()
		local app = open()
		app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
		app:frames(30)
		local slot = app:state("panel_sessions")["chat:chat-1"].active
		local source = table.clone(app:state(`chat.lane.{slot}.session`))
		source.access = "edits"
		app:set_state(`chat.lane.{slot}.session`, source)
		app:frames(20)
		app:fill(BOX, "/side")
		app:key("Enter")
		app:frames(30)
		local id = unsent(app)
		expect(app:state(`chat_lane_access_{id}`)).to_be("edits")
		expect(app:state(`chat_lane_effort_{id}`)).to_be("medium")
		if manual then
			app:set_state(`chat_lane_access_{id}`, "full")
			app:set_state(`chat_lane_effort_{id}`, "high")
		end
		source = table.clone(source)
		source.access, source.effort = "supervised", "low"
		app:set_state(`chat.lane.{slot}.session`, source)
		app:frames(20)
		local access, effort = if manual then "full" else "supervised", if manual then "high" else "low"
		expect(app:state(`chat_lane_access_{id}`)).to_be(access)
		expect(app:state(`chat_lane_effort_{id}`)).to_be(effort)
		app:set_state(`chat.lane.{slot}.session`, nil)
		app:frames(30)
		expect(app:state(`chat_lane_access_{id}`)).to_be(access)
		expect(app:state(`chat_lane_effort_{id}`)).to_be(effort)
		expect(app:state(`chat_lane_seeded_{id}`).access).to_be("supervised")
		expect(app:state(`chat_lane_seeded_{id}`).effort).to_be("low")
		app:set_state(`chat_lane_device_{id}`, "box")
		app:frames(20)
		app:fill(BOX, "keep the known configuration")
		app:key("Enter")
		app:frames(30)
		expect(calls(app)).to_contain(`create:chat-1:{id}`)
		expect(calls(app)).to_contain(`create_source:{id}:side-a`)
		local sent_access = if manual then access else ""
		expect(calls(app)).to_contain(`pick:{id}:codex/gpt-6.1:codex:{effort}:{sent_access},`)
		expect(app:error()).to_be(nil)
	end)
end

for _, empty in { false, true } do
	test(`side creation: an independent sender tab owns its side on the {if empty then "empty" else "history"} path in the current panel`, function()
		local app = open()
		app:command("sender_tab")
		app:frames(30)
		app:fill(BOX, "/side")
		app:key("Enter")
		app:frames(30)
		local id = unsent(app)
		expect(id).never.to_be("")
		expect(app:state("chat_lanes_unsent")[id]).to_be("chat-2")
		expect(app:state("chat_lanes_sources")[id]).to_be("chat-2")
		local panel = app:state("panel_sessions")["chat:chat-1"]
		local found = false
		for _, tab in panel.tabs do
			if tab.chat == id then
				found = true
				expect(panel.active).to_be(tab.id)
			end
		end
		expect(found).to_be(true)
		if empty then app:set_state(`chat_lane_device_{id}`, "box"); app:frames(20) end
		app:fill(BOX, "beside the independent sender")
		app:key("Enter")
		app:frames(40)
		if empty then
			expect(calls(app)).to_contain(`create:chat-2:{id}`)
			expect(calls(app)).to_contain(`create_source:{id}:chat-2`)
		else
			expect(calls(app)).to_contain(`history:chat-2:{id}:side`)
			expect(calls(app)).to_contain(`owner:{id}:chat-2`)
		end
		app:scroll('.side-chat-tab >> #transcript', -10000)
		app:frames(12)
		app:hover(`.side-chat-tab >> "This is {id}"`)
		app:frames(20)
		app:click('.side-chat-tab >> role:button "Add to chat"')
		app:frames(20)
		local drafts = app:state("chat.composer.drafts")
		expect(drafts["chat-2"].cargo[1].quote).to_be(`This is {id}`)
		expect(drafts["chat-1"] == nil or #drafts["chat-1"].cargo == 0).to_be(true)
		expect(app:error()).to_be(nil)
	end)
end

for _, move in { "branch", "checkout" } do
	test(`side creation: a lost create reply cannot change the same id's {move}`, function()
		local app = open()
		app:command("create_hold")
		app:command("launch_side")
		app:frames(30)
		local id = unsent(app)
		app:fill(BOX, "keep the original checkout")
		app:key("Enter")
		app:frames(10)
		app:command("create_fail")
		app:frames(20)
		app:set_state(`chat_lane_{move}_{id}`, if move == "branch" then "feature" else "worktree")
		app:frames(20)
		app:key("Enter")
		app:frames(30)
		expect(occurrences(calls(app), `history:chat-1:{id}:side`)).to_be(1)
		expect(calls(app)).never.to_contain("send:")
		expect(app:text(BOX)).to_contain("keep the original checkout")
		expect(unsent(app)).to_be(id)
		expect(app:error()).to_be(nil)
	end)
end

for _, worktree in { false, true } do
	test(`side creation: a failed first dispatch retries fresh once without recreating{if worktree then " its worktree" else ""}`, function()
		local app = open()
		app:command("launch_side")
		app:frames(30)
		local id = unsent(app)
		if worktree then app:set_state(`chat_lane_checkout_{id}`, "worktree"); app:frames(20) end
		app:command("send_fails")
		app:fill(BOX, "retry the first dispatch")
		app:key("Enter")
		app:frames(30)
		expect(unsent(app)).to_be(id)
		expect(app:state("chat_lanes_sources")[id]).to_be("chat-1")
		expect(app:state("chat_lanes_attempts")[id].created).to_be(true)
		app:set_state("test_send_fails", false)
		app:set_state(`chat_lane_project_{id}`, "p2")
		app:frames(20)
		app:click(BOX)
		app:key("Enter")
		app:frames(30)
		expect(calls(app)).never.to_contain("create:")
		expect(occurrences(calls(app), `send:{id}:retry the first dispatch:fresh`)).to_be(1)
		expect(app:tree(".side-chat-tab")).to_contain("Switch back to retry")
		expect(app:text(BOX)).to_contain("retry the first dispatch")
		app:set_state(`chat_lane_project_{id}`, "p1")
		app:frames(20)
		app:click(BOX)
		app:key("Enter")
		app:frames(30)
		expect(occurrences(calls(app), `history:chat-1:{id}:side`)).to_be(1)
		expect(occurrences(calls(app), `send:{id}:retry the first dispatch:fresh`)).to_be(2)
		if worktree then expect(occurrences(calls(app), ":supervised:worktree")).to_be(2) end
		expect(app:state("chat_lanes_unsent")[id]).to_be(nil)
		expect(app:state("chat_lanes_attempts")[id]).to_be(nil)
		expect(app:error()).to_be(nil)
	end)
end

test("side creation: concurrent first submits cannot duplicate creation", function()
	local app = open()
	app:command("create_hold")
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:fill(BOX, "first submit")
	app:key("Enter")
	app:frames(10)
	app:fill(BOX, "second submit")
	app:key("Enter")
	app:frames(20)
	expect(occurrences(calls(app), `history:chat-1:{id}:side`)).to_be(1)
	expect(calls(app)).never.to_contain("send:")
	expect(app:text(BOX)).to_contain("second submit")
	app:command("create_fail")
	app:frames(20)
	expect(app:text(BOX)).to_contain("first submit\n\nsecond submit")
	expect(app:error()).to_be(nil)
end)

test("side creation: losing every source view refuses creation until it returns", function()
	local app = open()
	app:command("sender_tab")
	app:frames(30)
	local slot = app:state("panel_sessions")["chat:chat-1"].active
	local source = app:state(`chat.lane.{slot}.session`)
	app:fill(BOX, "/side")
	app:key("Enter")
	app:frames(30)
	local id = unsent(app)
	local registry = app:state("sessions")
	local absent = table.clone(registry)
	absent.chats = { registry.chats[1] }
	app:set_state("sessions", absent)
	app:set_state(`chat.lane.{slot}.session`, nil)
	app:frames(20)
	app:fill(BOX, "keep my destination")
	app:key("Enter")
	app:frames(20)
	expect(calls(app)).never.to_contain("history:")
	expect(calls(app)).never.to_contain("create:")
	expect(calls(app)).never.to_contain("send:")
	expect(app:text(BOX)).to_contain("keep my destination")
	expect(unsent(app)).to_be(id)
	app:set_state("sessions", registry)
	app:set_state(`chat.lane.{slot}.session`, source)
	app:frames(20)
	app:click(BOX)
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain(`send:{id}:keep my destination:fresh`)
	expect(app:error()).to_be(nil)
end)

for _, moved in { false, true } do
	test(`side creation: an archived source keeps its authoritative place{if moved then " when moved" else ""}`, function()
		local app = open()
		app:command("launch_side")
		app:frames(30)
		local id = unsent(app)
		local now = table.clone(app:state("sessions"))
		now.archived, now.chats = now.chats, {}
		app:set_state("sessions", now)
		app:set_state("chat.session", nil)
		if moved then app:set_state(`chat_lane_project_{id}`, "p2") end
		app:frames(20)
		app:fill(BOX, "use the archived source")
		app:key("Enter")
		app:frames(30)
		expect(calls(app)).to_contain(if moved then `create:chat-1:{id}` else `history:chat-1:{id}:side`)
		expect(calls(app)).to_contain(`send:{id}:use the archived source:fresh`)
		expect(app:error()).to_be(nil)
	end)
end

test("side creation: a promoted source resolves its owner after the registry arrives", function()
	local app = open()
	app:command("promote_side")
	app:command("children_missing")
	app:frames(20)
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	expect(id).never.to_be("")
	app:command("explicit_side")
	app:frames(20)
	app:fill(BOX, "use the real owner")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain(`owner:{id}:chat-1`)
	expect(calls(app)).to_contain(`history:side-a:{id}:side`)
	expect(calls(app)).never.to_contain(`owner:{id}:side-a`)
	expect(calls(app)).to_contain(`send:{id}:use the real owner:fresh`)
	expect(app:error()).to_be(nil)
end)

test("side creation: delayed remote devices cannot redirect a handed-off question", function()
	local app = open(true)
	local source = table.clone(app:state("chat.session"))
	local now = table.clone(app:state("sessions"))
	source.device = "remote-later"
	now.chats = { table.clone(now.chats[1]) }
	now.chats[1].device = source.device
	now.projects = table.clone(now.projects)
	now.projects[1] = table.clone(now.projects[1])
	now.projects[1].device = source.device
	app:set_state("sessions", now)
	app:set_state("chat.session", source)
	app:frames(20)
	app:fill(MAIN, "/side keep the remote host")
	app:key("Enter")
	app:frames(40)
	expect(calls(app)).to_contain("history_device:remote-later")
	expect(calls(app)).never.to_contain("create:")
	local id = calls(app):match("history:chat%-1:([%w%-]+)") :: string
	expect(id).never.to_be(nil)
	expect(app:state(`chat_lane_device_{id}`)).to_be("remote-later")
	expect(app:error()).to_be(nil)
end)

test("side creation: the picker can return to its original Cloud host and project", function()
	local app = open()
	local source = table.clone(app:state("chat.session"))
	local now = table.clone(app:state("sessions"))
	source.device = "cloud-original"
	now.chats = { table.clone(now.chats[1]) }
	now.chats[1].device = source.device
	app:set_state("sessions", now)
	app:set_state("chat.session", source)
	app:command("launch_side")
	app:frames(30)
	local id = unsent(app)
	app:set_state(`chat_lane_project_{id}`, "p2")
	app:frames(20)
	expect(app:state(`chat_lane_device_{id}`)).to_be("d")
	app:click('.side-chat-tab >> role:button "Branch"')
	app:frames(15)
	app:click('role:menuitem "Device"')
	app:frames(15)
	expect(app:has('role:option "Cloud"')).to_be(true)
	app:click('role:option "Cloud"')
	app:frames(20)
	expect(app:state(`chat_lane_device_{id}`)).to_be("cloud-original")
	expect(app:state(`chat_lane_project_{id}`)).to_be("p1")
	app:key("Escape")
	app:frames(15)
	app:fill(BOX, "back on the original Cloud host")
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain(`history:chat-1:{id}:side`)
	expect(calls(app)).to_contain("history_device:cloud-original")
	expect(calls(app)).never.to_contain("create:")
	expect(app:error()).to_be(nil)
end)
