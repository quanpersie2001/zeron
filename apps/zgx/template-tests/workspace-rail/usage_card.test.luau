local RING = "#workspace-usage-claude-code"
local CARD = ".hover-card-frame"

-- `has` finds what is hidden too; the tree's line says so.
local function shows(app: any): boolean
	if not app:has(CARD) then
		return false
	end
	local line = string.match(app:tree(CARD), "^[^\n]*") :: string
	return string.find(line, " hidden", 1, true) == nil
end

local function settle(app: any)
	app:wait("#nope", { timeout_ms = 500 })
end

test("workspace rail usage: the card goes as its ring is clicked, and is back on the next hover", function()
	local app = mount("usage_card_fixture.luau")
	app:resize(1000, 800)
	app:frames(20)
	expect(shows(app)).to_be(false)
	app:hover(RING)
	settle(app)
	expect(shows(app)).to_be(true)
	app:click(RING)
	settle(app)
	expect(shows(app)).to_be(false)
	app:hover("#workspace-settings")
	settle(app)
	app:hover(RING)
	settle(app)
	expect(shows(app)).to_be(true)
end)


test("workspace rail usage: each window keeps its reset while Harnesses targets another device", function()
	local app = mount("usage_card_fixture.luau")
	app:resize(900, 800)
	app:frames(20)
	app:set_state("agents", {state = "ready", target = "box", list = {}})
	app:frames(10)
	app:hover('role:button ~"Claude Code"')
	expect(app:wait(".hover-card-frame", {timeout_ms = 3000})).to_be(true)
	expect(app:tree(".hover-card-frame")).to_contain("resets")
	expect(app:error()).to_be(nil)
end)
