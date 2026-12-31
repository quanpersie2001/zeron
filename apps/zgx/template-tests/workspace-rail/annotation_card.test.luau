local CARD = ".hover-card-frame"

local function open(target: string): (any, string)
	local app = mount("annotation_card_fixture.luau")
	app:resize(900, 800)
	app:frames(20)
	expect(app:error()).to_be_nil()
	app:hover(target)
	expect(app:wait(CARD, { timeout_ms = 3000 })).to_be(true)
	app:frames(20)
	return app, app:tree(CARD)
end

local function before(tree: string, first: string, second: string)
	local a, b = string.find(tree, first, 1, true), string.find(tree, second, 1, true)
	expect(a ~= nil and b ~= nil and a < b).to_be(true)
end

test("workspace rail annotations: a sent message's card has what was said, then its passage, each one's number by it", function()
	local app, tree = open('"3 annotations"')
	before(tree, "Why this one?", "The passage picked out")
	before(tree, "The passage picked out", "And this?")
	before(tree, "And this?", "A second passage")
	before(tree, "A second passage", "One with nothing said of it")
	expect(tree).to_contain('"2"')
	expect(tree).to_contain('"3"')
	expect(tree).to_contain('"7"')
	expect(tree).never.to_contain('"1"')
	expect(tree).never.to_contain("Annotation")
	local height = tonumber(string.match(tree, "^[^\n]- [%d.]+x([%d.]+)")) :: number
	expect(height < 260).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("workspace rail annotations: the composer's card is laid out the same, one alone without its number", function()
	local _, tree = open('role:button ~"Why this one?"')
	before(tree, "Why this one?", "The passage picked out")
	expect(tree).never.to_contain('"1"')
end)
