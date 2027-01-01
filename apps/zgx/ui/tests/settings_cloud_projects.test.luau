local PAGE = "#settings-page"
local NAV = "#settings-nav"

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("fixture.cloud_projects")
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "Projects"`)
	app:frames(30)
	return app
end

local function headings(app: any): { string }
	local out = {}
	for line in app:tree("#setting-projects"):gmatch("[^\n]+") do
		local name = line:match('heading "([^"]*)"')
		if name then
			table.insert(out, name)
		end
	end
	return out
end

test("your computers' groups and rows are as they were", function()
	local app = open()
	expect(app:tree(PAGE)).never.to_contain("Cloud")
	local heads = headings(app)
	expect(heads[1]).to_be("MacBook Pro")
	expect(heads[2]).to_be("devbox")
	local page = app:tree(PAGE)
	expect(page).to_contain("4 chats · /work/atlas")
	expect(page).to_contain("2 chats · /srv/borealis")
	expect(page).to_contain("No chats · /work/zeron")
end)

test("signed-in settings keep synced projects without offering hosted services", function()
	local app = open()
	expect(app:tree(NAV)).never.to_contain("Billing")
	expect(app:tree(NAV)).never.to_contain("Cloud")
	expect(app:error()).to_be(nil)
end)
