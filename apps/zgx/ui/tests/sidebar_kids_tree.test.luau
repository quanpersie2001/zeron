local SIDE = "#wide"

local function open(): any
	local app = mount("sidebar_fixture.luau")
	app:resize(900, 1200)
	app:frames(30)
	app:set_state("test_sidebar_organize", { "project" })
	app:set_state("test_sidebar_activity", false)
	app:set_state("test_sidebar_places", { pinned = {}, sections = {} })
	app:set_state("test_sidebar_folded", {})
	app:set_state("test_sidebar_expanded", {})
	app:set_state("test_sidebar_selected", nil)
	app:set_state("test_sidebar_opened_kids", {})
	app:set_state("test_sidebar_compact_false", true)
	app:frames(50)
	return app
end

local WANTED = {
	["Fix the build"] = true,
	["bb/l42-deploy"] = true,
	["L42 · qa"] = true,
	["L42 · review"] = true,
	["bb/l42-deploy · devbox"] = true,
	["L42 · load test"] = true,
	["bb/l42-many"] = true,
	["L42 · job 1"] = true,
	["L42 · job 2"] = true,
	["L42 · job 3"] = true,
	["L42 · job 4"] = true,
	["L42 · job 5"] = true,
	["L42 · job 6"] = true,
	["L42 · job 7"] = true,
	["Show 2 more"] = true,
	["Show 1 more"] = true,
	["Show less"] = true,
	["L45 · arch config"] = true,
}

local function fold(app: any, label: string)
	app:hover(`{SIDE} >> role:button "Fix the build"`)
	app:frames(20)
	app:click(`{SIDE} >> role:button "{label}"`)
	app:frames(60)
end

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

local function folded(app: any): any
	return app:state("test_sidebar_folded") :: any
end

local function second(app: any, title: string): string
	local out = {}
	for line in app:tree(`{SIDE} >> role:button "{title}"`):gmatch("[^\n]+") do
		local words = line:match(' text "([^"]*)"')
		if words and not line:find(" hidden", 1, true) and words ~= title and not words:match("^%d+[smhdw]$") then
			table.insert(out, words)
		end
	end
	return table.concat(out, " ")
end

test("a parent's delegated children hang under it in order, indented at every Organize level", function()
	local app = open()
	local expected = "Fix the build,bb/l42-deploy,L42 · qa,L42 · review,bb/l42-deploy · devbox,L42 · load test,bb/l42-many,L42 · job 1,L42 · job 2,L42 · job 3,L42 · job 4,L42 · job 5,Show 2 more,L45 · arch config"
	for _, organize in { {}, { "project" }, { "device" }, { "project", "device" }, { "device", "project" } } do
		app:set_state("test_sidebar_organize", organize)
		app:frames(50)
		local case = if #organize == 0 then "none" else table.concat(organize, ">")
		expect(`{case}: {labels(app)}`).to_be(`{case}: {expected}`)
		local parent = lead(app, "Fix the build")
		local group = lead(app, "bb/l42-deploy")
		local kid = lead(app, "L42 · qa")
		local direct = lead(app, "L45 · arch config")
		expect(`{case}: group {group > parent}`).to_be(`{case}: group true`)
		expect(`{case}: kid {kid > group}`).to_be(`{case}: kid true`)
		expect(`{case}: direct {direct > parent}`).to_be(`{case}: direct true`)
		expect(`{case}: direct {direct < kid}`).to_be(`{case}: direct true`)
	end
	expect(app:error()).to_be_nil()
end)

test("kids are open by default; the parent chevron and group headers fold them, remembered, without opening the parent", function()
	local app = open()
	expect(shows(app, "L42 · qa")).to_be(true)
	expect(folded(app)["kids:a1"]).to_be(nil)
	fold(app, "Fold child chats")
	expect(folded(app)["kids:a1"]).to_be(true)
	expect(shows(app, "Fix the build")).to_be(true)
	expect(shows(app, "L42 · qa")).to_be(false)
	expect(shows(app, "L45 · arch config")).to_be(false)
	expect(app:state("test_sidebar_selected")).to_be(nil)
	fold(app, "Unfold child chats")
	expect(folded(app)["kids:a1"]).to_be(nil)
	expect(shows(app, "L42 · qa")).to_be(true)

	app:click(`{SIDE} >> role:button "bb/l42-deploy"`)
	app:frames(60)
	expect(folded(app)["kids:a1/main"]).to_be(true)
	expect(shows(app, "L42 · qa")).to_be(false)
	expect(shows(app, "L42 · load test")).to_be(true)
	expect(app:state("test_sidebar_selected")).to_be(nil)
end)

test("a parent kept as a folded group's peek shows only its pressing kids, flat", function()
	for _, organize in { { "project" }, { "project", "device" } } do
		local app = open()
		app:set_state("test_sidebar_organize", organize)
		app:frames(50)
		app:click(`{SIDE} >> role:button "Atlas"`)
		app:frames(80)
		local case = table.concat(organize, ">")
		expect(`{case}: parent {shows(app, "Fix the build")}`).to_be(`{case}: parent true`)
		expect(`{case}: pressing kid {shows(app, "L42 · load test")}`).to_be(`{case}: pressing kid true`)
		expect(`{case}: group {shows(app, "bb/l42-deploy")}`).to_be(`{case}: group false`)
		expect(`{case}: quiet kid {shows(app, "L42 · qa")}`).to_be(`{case}: quiet kid false`)
		expect(`{case}: pager {shows(app, "Show 2 more")}`).to_be(`{case}: pager false`)
		expect(`{case}: direct {shows(app, "L45 · arch config")}`).to_be(`{case}: direct false`)
		expect(app:error()).to_be_nil()
	end
end)

test("a folded kid group keeps its most pressing kid status", function()
	local app = open()
	app:click(`{SIDE} >> role:button "bb/l42-deploy · devbox"`)
	app:frames(60)
	expect(folded(app)["kids:a1/away"]).to_be(true)
	expect(shows(app, "L42 · load test")).to_be(false)
	local tree = app:tree(`{SIDE} >> role:button "bb/l42-deploy · devbox"`)
	expect(tree:find("Pending Approval", 1, true) ~= nil).to_be(true)
end)

test("a kid group's pager shows five, expands and collapses, and keeps the selected kid shown", function()
	local app = open()
	expect(shows(app, "L42 · job 5")).to_be(true)
	expect(shows(app, "L42 · job 6")).to_be(false)
	expect(shows(app, "Show 2 more")).to_be(true)
	app:click(`{SIDE} >> role:button "Show 2 more"`)
	app:frames(60)
	expect(((app:state("test_sidebar_expanded") :: any) or {})["kids:a1/many/more"]).to_be(true)
	expect(shows(app, "L42 · job 6")).to_be(true)
	expect(shows(app, "L42 · job 7")).to_be(true)
	expect(shows(app, "Show less")).to_be(true)
	app:click(`{SIDE} >> role:button "Show less"`)
	app:frames(60)
	expect(shows(app, "L42 · job 6")).to_be(false)
	expect(shows(app, "Show 2 more")).to_be(true)
	app:set_state("test_sidebar_selected", "m6")
	app:frames(50)
	expect(shows(app, "L42 · job 6")).to_be(true)
	expect(shows(app, "L42 · job 7")).to_be(false)
	expect(shows(app, "Show 1 more")).to_be(true)
end)

test("a kid row keeps the archive corner away under the pointer", function()
	local app = open()
	local kid = `{SIDE} >> role:button "L42 · qa"`
	app:hover(kid)
	app:frames(20)
	expect(app:has(`{kid} >> role:button "Archive"`)).to_be(false)
	local parent = `{SIDE} >> role:button "Fix the build"`
	app:hover(parent)
	app:frames(20)
	expect(app:has(`{parent} >> role:button "Archive"`)).to_be(true)
end)

test("clicking a kid opens it through its parent, not as a sidebar selection", function()
	local app = open()
	app:click(`{SIDE} >> role:button "L42 · qa"`)
	app:frames(20)
	local opened = (app:state("test_sidebar_opened_kids") :: any) or {}
	expect(opened[1]).to_be("a1>k1>L42 · qa")
	expect(app:state("test_sidebar_selected")).to_be(nil)
end)

test("an elsewhere kid names its device even organized by device", function()
	local app = open()
	app:set_state("test_sidebar_organize", { "device" })
	app:set_state("test_sidebar_compact_false", false)
	app:frames(50)
	expect(second(app, "L42 · load test")).to_be("Atlas · devbox · bb/l42-deploy")
	expect(second(app, "L42 · qa")).to_be("Atlas · bb/l42-deploy")
end)

test("Pinned and Activity show a parent alone, never its children", function()
	local app = open()
	app:set_state("test_sidebar_places", { pinned = { "a1" }, sections = {} })
	app:frames(60)
	expect(shows(app, "Fix the build")).to_be(true)
	expect(shows(app, "bb/l42-deploy")).to_be(false)
	expect(shows(app, "L42 · qa")).to_be(false)
	app:set_state("test_sidebar_places", { pinned = {}, sections = {} })
	app:frames(60)
	expect(shows(app, "L42 · qa")).to_be(true)
	app:set_state("test_sidebar_activity", true)
	app:frames(60)
	expect(shows(app, "Fix the build")).to_be(true)
	expect(shows(app, "bb/l42-deploy")).to_be(false)
	expect(shows(app, "L42 · qa")).to_be(false)
end)

test("a folded parent counts its hidden kids and tells the most pressing one's status", function()
	local app = open()
	fold(app, "Fold child chats")
	local row = app:tree(`{SIDE} >> role:button "Fix the build"`)
	expect(row).to_contain('"11"')
	expect(row).to_contain("Pending Approval")
end)
