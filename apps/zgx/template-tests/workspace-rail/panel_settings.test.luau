local PANELS = "screens/shell/view.luau::shell_panel_open"
local WIDTH = "shell_files_shown_width"

local function width(app: any): number
	return app:state(WIDTH) :: number
end

local function open_in(app: any): boolean
	return ((app:state(PANELS) :: any) or {}).a2 == true
end

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1400, 1000)
	app:frames(30)
	app:click('#shell-sidebar >> role:button "Write the docs"')
	app:frames(20)
	app:command("shell.toggle_files")
	app:frames(60)
	expect(width(app) > 0).to_be(true)
	return app
end

test("workspace rail settings: the panel goes at once over settings, and is back as it was after", function()
	local app = open()
	local was = width(app)
	app:command("shell.settings")
	app:frames(2)
	expect(width(app)).to_be(0)
	expect(open_in(app)).to_be(true)
	app:key("Escape")
	app:frames(2)
	expect(width(app)).to_be(was)
end)

test("workspace rail settings: the panel's keys change nothing over settings", function()
	local app = open()
	app:command("shell.settings")
	app:frames(20)
	for _, id in { "shell.toggle_files", "shell.toggle_files_tab", "shell.toggle_terminal" } do
		app:command(id)
		app:frames(20)
		expect(width(app)).to_be(0)
		expect(open_in(app)).to_be(true)
	end
end)
