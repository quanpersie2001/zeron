local SIDE = "#shell-sidebar"
local K = "screens/shell/sidebar.luau::"
local KIDS = "bb/l42-deploy,L42 · qa,L42 · review,L42 · load test,L45 · arch config"

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 1100)
	app:frames(30)
	app:command("atlas_on_box")
	app:command("delegate_build")
	app:frames(10)
	return app
end

local function set(app: any, organize: { string })
	app:set_state(`{K}shell_sidebar_organize`, organize)
	app:set_state(`{K}shell_sidebar_folded`, {})
	app:frames(40)
end

local WANTED = {
	["Atlas"] = true,
	["Borealis"] = true,
	["MacBook Pro"] = true,
	["devbox"] = true,
	["Fix the build"] = true,
	["Write the docs"] = true,
	["Tidy the tests"] = true,
	["Profile on the box"] = true,
	["Ship the release"] = true,
	["Answer the review"] = true,
	["bb/l42-deploy"] = true,
	["L42 · qa"] = true,
	["L42 · review"] = true,
	["bb/l42-deploy · devbox"] = true,
	["L42 · load test"] = true,
	["L45 · arch config"] = true,
}

type Row = { label: string, y: number, lead: number }
local function rows(app: any): { Row }
	local out: { Row } = {}
	local cur: Row? = nil
	local tree = app:tree(SIDE) :: string
	for line in tree:gmatch("[^\n]+") do
		local label = line:match(' button "([^"]+)"')
		if label then
			cur = nil
			if WANTED[label] then
				local y = tonumber(line:match(" %-?%d+,(%-?%d+) ")) :: number
				cur = { label = label, y = y, lead = -1 }
				table.insert(out, cur :: Row)
			end
		elseif cur and (cur :: Row).lead < 0 then
			local x = line:match(" (%-?%d+),%-?%d+ %d+x%d+")
			if x and line:find(" img ", 1, true) then
				(cur :: Row).lead = tonumber(x) :: number
			end
		end
	end
	table.sort(out, function(a: Row, b: Row)
		return a.y < b.y
	end)
	return out
end

local function labels(app: any): string
	local out = {}
	for _, r in rows(app) do
		table.insert(out, r.label)
	end
	return table.concat(out, ",")
end

local function lead(app: any, label: string): number
	for _, r in rows(app) do
		if r.label == label then
			return r.lead
		end
	end
	return -1
end

local function shows(app: any, label: string): boolean
	return app:has(`{SIDE} >> role:button "{label}"`)
end

local function row_text(app: any, label: string): string
	return app:tree(`{SIDE} >> role:button "{label}"`)
end

local function second(app: any, title: string): string
	local out = {}
	for line in app:tree(`{SIDE} >> role:button "{title}"`):gmatch("[^\n]+") do
		local words = line:match(' text "([^"]*)"')
		if words and not line:find(" hidden", 1, true) and words ~= title and not words:match("^%d+[smhdw]$") and words ~= "now" and not words:match("^%u$") then
			table.insert(out, words)
		end
	end
	return table.concat(out, " ")
end

local SETTINGS = {
	{
		name = "none",
		organize = {},
		rows = `Fix the build,{KIDS},Profile on the box,Write the docs,Tidy the tests,Ship the release,Answer the review`,
	},
	{
		name = "project",
		organize = { "project" },
		rows = `Atlas,Fix the build,{KIDS},Profile on the box,Write the docs,Tidy the tests,Borealis,Ship the release,Answer the review`,
	},
	{
		name = "device",
		organize = { "device" },
		rows = `MacBook Pro,Fix the build,{KIDS},Write the docs,Tidy the tests,devbox,Profile on the box,Ship the release,Answer the review`,
	},
	{
		name = "project>device",
		organize = { "project", "device" },
		rows = `Atlas,MacBook Pro,Fix the build,{KIDS},Write the docs,Tidy the tests,devbox,Profile on the box,Borealis,devbox,Ship the release,Answer the review`,
	},
	{
		name = "device>project",
		organize = { "device", "project" },
		rows = `MacBook Pro,Atlas,Fix the build,{KIDS},Write the docs,Tidy the tests,devbox,Atlas,Profile on the box,Borealis,Ship the release,Answer the review`,
	},
}

test("shell kids hang under their parent at every Organize setting, never in their own device's group", function()
	local app = open()
	for _, st in SETTINGS do
		set(app, st.organize)
		expect(`{st.name}: {labels(app)}`).to_be(`{st.name}: {st.rows}`)
		local parent = lead(app, "Fix the build")
		local group = lead(app, "bb/l42-deploy")
		local kid = lead(app, "L42 · qa")
		local direct = lead(app, "L45 · arch config")
		expect(`{st.name}: group {group > parent}`).to_be(`{st.name}: group true`)
		expect(`{st.name}: kid {kid > group}`).to_be(`{st.name}: kid true`)
		expect(`{st.name}: direct {direct > parent}`).to_be(`{st.name}: direct true`)
		expect(`{st.name}: direct {direct < kid}`).to_be(`{st.name}: direct true`)
	end
	expect(shows(app, "A side helper")).to_be(false)
	expect(shows(app, "A legacy helper")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("a shell kid's second line carries its project, device and branch", function()
	local app = open()
	app:set_state(`{K}shell_sidebar_organize`, { "device" })
	app:set_state(`{K}shell_sidebar_compact`, false)
	app:frames(40)
	expect(second(app, "L42 · load test")).to_be("Atlas · devbox · bb/l42-deploy")
	expect(second(app, "L42 · qa")).to_be("Atlas · bb/l42-deploy")
	expect(app:error()).to_be_nil()
end)

test("clicking a shell kid routes to its parent and opens the child lane", function()
	local app = open()
	app:click(`{SIDE} >> role:button "Write the docs"`)
	app:frames(40)
	expect(app:state("shell_route_path")).to_be("/session/a2")
	app:click(`{SIDE} >> role:button "L42 · qa"`)
	app:frames(60)
	expect(app:state("shell_route_path")).to_be("/session/a1")
	expect(app:state("fixture_open_chat")).to_be("a1")
	local lane = ((app:state("panel_sessions") :: any) or {})["chat:a1"]
	expect(lane ~= nil).to_be(true)
	local found: any = nil
	for _, tab in lane.tabs do
		if tab.kind == "side_chat" and tab.chat == "k1" then
			found = tab
		end
	end
	expect(found ~= nil).to_be(true)
	expect(found.title).to_be("L42 · qa")
	expect(lane.active).to_be(found.id)
	local watched = (app:state("split_lanes") :: any) or {}
	expect(watched[found.id]).to_be("k1")
	local messages = (app:state(`chat.lane.{found.id}.messages`) :: any) or {}
	expect(messages[1].id).to_be("k1-m")
	expect(app:error()).to_be_nil()
end)

test("a shell kid that asks shows it on its row and bubbles to its parent", function()
	local app = open()
	app:set_state("chat.asks", { k2 = "approval" })
	app:frames(30)
	expect(row_text(app, "L42 · review")).to_contain("Pending Approval")
	expect(row_text(app, "Fix the build")).to_contain("Pending Approval")
	expect(app:error()).to_be_nil()
end)

test("a status filter hiding a shell parent hides its kids", function()
	local app = open()
	app:command("focus")
	app:frames(30)
	expect(shows(app, "Fix the build")).to_be(true)
	expect(shows(app, "L42 · qa")).to_be(true)
	app:set_state("sidebar.filter", { statuses = { "input" }, by = "Focus" })
	app:frames(30)
	expect(shows(app, "Fix the build")).to_be(false)
	expect(shows(app, "bb/l42-deploy")).to_be(false)
	expect(shows(app, "L42 · qa")).to_be(false)
	expect(shows(app, "L45 · arch config")).to_be(false)
	expect(shows(app, "Ship the release")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("the project filter hiding a shell parent hides its kids", function()
	local app = open()
	app:set_state(`{K}shell_sidebar_show_project_filter`, true)
	app:set_state(`{K}shell_sidebar_project`, "borealis")
	app:frames(40)
	expect(shows(app, "Fix the build")).to_be(false)
	expect(shows(app, "bb/l42-deploy")).to_be(false)
	expect(shows(app, "L42 · qa")).to_be(false)
	expect(shows(app, "Ship the release")).to_be(true)
	app:set_state(`{K}shell_sidebar_project`, "atlas")
	app:frames(40)
	expect(shows(app, "Fix the build")).to_be(true)
	expect(shows(app, "L42 · qa")).to_be(true)
	expect(app:error()).to_be_nil()
end)
