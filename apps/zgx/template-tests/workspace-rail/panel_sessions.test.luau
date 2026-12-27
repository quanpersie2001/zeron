local PANELS = "screens/shell/view.luau::shell_panel_open"
local WIDTH = "shell_files_shown_width"
local KID = '#shell-sidebar >> role:button "Find the flaky one"'

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1400, 1000)
	app:frames(30)
	app:command("tidy_side_chats")
	app:command("tidy_subagent")
	app:frames(30)
	-- The panel's module loads with the first panel shown.
	app:click('#shell-sidebar >> role:button "Write the docs"')
	app:frames(20)
	app:command("shell.toggle_files")
	app:frames(60)
	app:command("shell.toggle_files")
	app:frames(60)
	expect(app:state(WIDTH)).to_be(0)
	return app
end

local function opened(app: any): string
	local out: { string } = {}
	for id, on in (app:state(PANELS) :: any) or {} do
		if on then
			table.insert(out, id)
		end
	end
	table.sort(out)
	return table.concat(out, ",")
end

test("workspace rail panel: a child opened from another session opens its parent's panel alone", function()
	local app = open()
	app:click(KID)
	app:frames(60)
	expect(opened(app)).to_be("a3")
	expect((app:state(WIDTH) :: number) > 0).to_be(true)
	expect(app:has(".side-chat-tab")).to_be(true)

	app:click('#shell-sidebar >> role:button "Write the docs"')
	app:frames(60)
	expect(app:state(WIDTH)).to_be(0)

	app:click('#shell-sidebar >> role:button "Tidy the tests"')
	app:frames(60)
	expect((app:state(WIDTH) :: number) > 0).to_be(true)
end)

test("workspace rail panel: a child opened from a new chat leaves new chats without a panel", function()
	local app = open()
	app:command("shell.new_chat")
	app:frames(40)
	app:click(KID)
	app:frames(60)
	expect(opened(app)).to_be("a3")

	app:command("shell.new_chat")
	app:frames(60)
	expect(app:state(WIDTH)).to_be(0)
end)
