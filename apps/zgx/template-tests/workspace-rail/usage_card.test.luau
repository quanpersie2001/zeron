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
