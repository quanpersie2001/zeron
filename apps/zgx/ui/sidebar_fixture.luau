ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()

local places = ui.state("test_sidebar_places", { pinned = {}, sections = {} } :: any)
local selected = ui.state("test_sidebar_selected", nil :: string?)
local organize = ui.state("test_sidebar_organize", { "project" } :: any)
local activity = ui.state("test_sidebar_activity", false)
local folded = ui.state("test_sidebar_folded", {} :: any)
local expanded = ui.state("test_sidebar_expanded", {} :: any)
local opened_kids = ui.state("test_sidebar_opened_kids", {} :: any)

local projects = {
	{
		id = "atlas",
		name = "Atlas",
		hue = "violet",
		sessions = {
			{ id = "a1", title = "Fix the build", status = "working", time = "5m", device = "Mac", agent = "claude" },
			{ id = "a2", title = "Write the docs", time = "1h", device = "Mac" },
			{ id = "a3", title = "Tidy the tests", time = "2h", device = "Mac" },
		},
	},
	{
		id = "borealis",
		name = "Borealis",
		hue = "blue",
		sessions = {
			{ id = "b1", title = "Ship the release", status = "input", time = "3h", device = "Mac" },
			{ id = "b2", title = "Answer the review", time = "1d", device = "Box" },
		},
	},
}

local kids = {
	a1 = {
		groups = {
			{
				key = "main",
				label = "bb/l42-deploy",
				sessions = {
					{ id = "k1", title = "L42 · qa", time = "40s", agent = "claude", device = "Mac", branch = "bb/l42-deploy", project = "atlas" },
					{ id = "k2", title = "L42 · review", time = "2m", agent = "claude", device = "Mac", branch = "bb/l42-deploy", project = "atlas" },
				},
			},
			{
				key = "away",
				label = "bb/l42-deploy · devbox",
				sessions = {
					{ id = "k3", title = "L42 · load test", status = "approval", time = "4m", agent = "claude", device = "devbox", branch = "bb/l42-deploy", project = "atlas", elsewhere = true },
				},
			},
			{
				key = "many",
				label = "bb/l42-many",
				sessions = {
					{ id = "m1", title = "L42 · job 1", time = "1m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
					{ id = "m2", title = "L42 · job 2", time = "2m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
					{ id = "m3", title = "L42 · job 3", time = "3m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
					{ id = "m4", title = "L42 · job 4", time = "4m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
					{ id = "m5", title = "L42 · job 5", time = "5m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
					{ id = "m6", title = "L42 · job 6", time = "6m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
					{ id = "m7", title = "L42 · job 7", time = "7m", agent = "claude", device = "Mac", branch = "bb/l42-many", project = "atlas" },
				},
			},
		},
		direct = {
			{ id = "kd", title = "L45 · arch config", time = "8m", agent = "claude", device = "Mac", project = "atlas" },
		},
	},
}

local function sidebar(rail: boolean): Node
	return ds.Sidebar {
		compact = ui.state(`test_sidebar_compact_{rail}`, true),
		collapsed = ui.state(`test_sidebar_collapsed_{rail}`, rail),
		island = rail,
		selected = selected,
		places = places,
		organize = organize,
		activity = activity,
		folded = folded,
		expanded = expanded,
		kids = kids :: any,
		on_open_kid = function(parent: string, kid: string, title: string)
			opened_kids:push(`{parent}>{kid}>{title}`)
		end,
		projects = projects :: any,
		here = "Mac",
	}
end

return ui.row {
	w_full = true,
	h_full = true,
	ui.column { id = "wide", w = 280, h_full = true, sidebar(false) },
	ui.column { id = "rail", w = 80, h_full = true, sidebar(true) },
}
