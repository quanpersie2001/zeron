local function open(): any
	local app = mount("lanes_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	return app
end

local function restore(app: any)
	app:command("children_missing")
	app:frames(10)
	app:set_state("panel_sessions", {
		["chat:chat-1"] = {
			tabs = { { id = "saved-child", kind = "side_chat", chat = "side-a", title = "" } },
			active = "saved-child",
			visited = { "saved-child" },
		},
	})
	app:frames(30)
end

-- Icon SVGs have no name in tree(); only inspect the lead before the title, not the close button.
local function leading_image(tree: string, title: string): string?
	for line in tree:gmatch("[^\n]+") do
		if line:find(` text "{title}"`, 1, true) then
			return nil
		end
		local image = line:match("@(%d+) img .- 14x14")
		if image and not line:find(" hidden", 1, true) then
			return image
		end
	end
	return nil
end

test("a saved side_chat tab follows the registry's child-thread role in place", function()
	local app = open()
	restore(app)
	local before = 'role:tab "Side chat"'
	expect(app:has(before)).to_be(true)
	local old = app:tree(before)
	local old_image = leading_image(old, "Side chat")
	expect(old_image ~= nil or old:find('text "A"', 1, true) ~= nil).to_be(true)
	app:type('.side-chat-tab >> role:textbox', "kept draft")
	app:command("child_thread")
	app:frames(30)
	local after = 'role:tab "Audit the parser"'
	expect(app:has(after)).to_be(true)
	expect(app:has(before)).to_be(false)
	local changed = app:tree(after)
	local new_image = leading_image(changed, "Audit the parser")
	expect(new_image ~= nil and new_image ~= old_image).to_be(true)
	expect(changed).never.to_contain('text "A"')
	expect(app:tree('.side-chat-tab')).to_contain("kept draft")
	app:set_state("chat_lane_draft_side-a", "")
	app:frames(10)
	expect(app:tree('.side-chat-tab')).to_contain("Message this child thread…")
	expect(app:has('.side-chat-tab >> .lane-context')).to_be(false)
	expect(app:has('#session-lanes >> "Child threads"')).to_be(true)
	expect(app:has('#session-lanes >> role:button "Open child thread Audit the parser"')).to_be(true)
	expect(app:has('#session-lanes >> role:button "Open side chat Audit the parser"')).to_be(false)
	expect(app:has('#session-lanes >> "Subagents"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("a native subagent tab has no side-chat context line", function()
	local app = open()
	app:click('#session-lanes >> role:button "Open subagent scan the repo"')
	app:frames(30)
	expect(app:has('.subagent-tab')).to_be(true)
	expect(app:has('.subagent-tab >> .lane-context')).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("a child-thread tab cannot archive while working and can archive once resting", function()
	local app = open()
	restore(app)
	app:command("child_thread")
	app:frames(30)
	app:set_state("test_menu_of", "side-a")
	app:set_state("test_menu_pick", "Archive")
	app:command("tab_menu_pick")
	app:frames(10)
	expect(tostring(app:state("calls"))).never.to_contain("archive:side-a")
	app:command("side_rests")
	app:frames(10)
	app:command("tab_menu_pick")
	app:frames(20)
	expect(tostring(app:state("calls"))).to_contain("archive:side-a")
	expect(app:error()).to_be(nil)
end)

test("a child-thread tab's Delete action opens the confirmation", function()
	local app = open()
	restore(app)
	app:command("child_thread")
	app:frames(30)
	app:set_state("test_menu_of", "side-a")
	app:command("tab_menu")
	local menu = tostring(app:state("test_menu_labels"))
	expect(menu).to_contain("Archive")
	expect(menu).to_contain("Delete…")
	app:set_state("test_menu_pick", "Delete…")
	app:command("tab_menu_pick")
	app:frames(10)
	expect(tostring(app:state("calls"))).to_contain("deleted_with:side-a")
	expect(app:state("shell_delete_open")).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("child-thread fallback and explicit or legacy side-chat roles stay distinct", function()
	local app = open()
	app:command("lane_role")
	expect(app:state("test_lane_role")).to_be("side-chat")
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	app:frames(30)
	expect(app:tree('.side-chat-tab')).to_contain("Ask the side chat…")
	app:command("thread_untitled")
	app:command("lane_role")
	expect(app:state("test_lane_title")).to_be("Child thread")
	expect(app:state("test_native_title")).to_be("Subagent")
	app:command("explicit_side")
	app:command("lane_role")
	expect(app:state("test_lane_role")).to_be("side-chat")
	expect(app:state("test_lane_title")).to_be("Side chat")
	expect(app:error()).to_be(nil)
end)

test("untitled child threads have a label in lanes, panel home and the opened tab", function()
	local app = open()
	app:command("thread_untitled")
	app:command("panel_home")
	app:frames(30)
	expect(app:has('#session-lanes >> role:button "Open child thread Child thread"')).to_be(true)
	app:click('#panel-home-thread-list >> role:button "Open child thread Child thread"')
	app:frames(30)
	expect(app:has('role:tab "Child thread"')).to_be(true)
	app:command("child_thread")
	app:frames(30)
	expect(app:has('role:tab "Audit the parser"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("untitled child threads in the sidebar follow language changes without saving a translated title", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 1100)
	app:frames(30)
	app:command("delegate_build")
	local now = table.clone(app:state("sessions"))
	local child = table.clone(now.children.a1[1])
	local named = table.clone(now.children.a1[2])
	child.title = ""
	named.title = "New child thread"
	now.children = { a1 = { child, named } }
	app:set_state("sessions", now)
	app:frames(30)
	expect(app:has('#shell-sidebar >> role:button "Child thread"')).to_be(true)
	app:set_state("settings_language", "zh-Hans")
	app:frames(30)
	expect(app:has('#shell-sidebar >> role:button "New child thread"')).to_be(true)
	app:click('#shell-sidebar >> role:button "子对话"')
	app:frames(60)
	local lane = app:state("panel_sessions")["chat:a1"]
	expect(lane.tabs[1].chat).to_be(child.id)
	expect(lane.tabs[1].title).to_be("")
	expect(app:error()).to_be(nil)
end)

test("the agents tray names native subagents and child threads without including side chats", function()
	local app = mount("chat_fixture.luau")
	app:resize(900, 700)
	app:command("go_s2")
	app:frames(30)
	app:command("explicit_side_child")
	app:frames(30)
	expect(app:has('role:button "Open Child threads"')).to_be(false)
	expect(app:has('role:button "Open Subagents"')).to_be(false)
	app:command("child_chats")
	app:frames(30)
	expect(app:has('role:button "Open Child threads"')).to_be(true)
	app:command("subagents_running")
	app:frames(30)
	expect(app:has('role:button "Open Subagents and child threads"')).to_be(true)
	app:click('role:button "Open Subagents and child threads"')
	app:frames(30)
	expect(app:has('role:button "Open audit the parser"')).to_be(true)
	expect(app:has('role:button "Open scan the repo"')).to_be(true)
	expect(app:has('role:button "Open draft the release notes"')).to_be(false)
	expect(app:has('role:button "Open my own side chat"')).to_be(false)
	local now = table.clone(app:state("sessions"))
	now.children = { s2 = { { id = "k1", parent = "s2", title = "", device = "mac", status = "working", child_kind = "subagent" } } }
	app:set_state("sessions", now)
	app:frames(30)
	expect(app:has('role:button "Open Child thread"')).to_be(true)
	expect(app:has('role:button "Stop Child thread"')).to_be(true)
	expect(app:has('role:button "Open audit the parser"')).to_be(false)
	expect(app:error()).to_be(nil)
end)
