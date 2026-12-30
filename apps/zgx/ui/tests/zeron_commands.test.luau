local commands = require("../screens/chat/zeron_commands")

local function parsed(text: string, taken: { [string]: boolean }?): string
	local name, arg = commands.of_text(text, commands.rows(taken or {}, true, true))
	return `{name or "-"}|{arg or "-"}`
end

test("Zeron commands keep bare commands and only side accepts text", function()
	expect(parsed("/side")).to_be("side|-")
	expect(parsed("/side \n \t")).to_be("side|-")
	expect(parsed("/files  ")).to_be("files|-")
	expect(parsed("/side  ask this \n and this  ")).to_be("side|ask this \n and this")
	expect(parsed("/files abc")).to_be("-|-")
	expect(parsed("/sidebar")).to_be("-|-")
	expect(parsed("/sideways x")).to_be("-|-")
end)

test("side collision uses the existing Zeron namespace including arguments", function()
	expect(parsed("/side x", { side = true })).to_be("-|-")
	expect(parsed("/zeron:side x", { side = true })).to_be("side|x")
	expect(parsed("/zeron:side", { side = true })).to_be("side|-")
	expect(parsed("/zeron:side x")).to_be("side|x")
end)

test("side is hidden in a child thread and available in an unsent side composer", function()
	local blocked = commands.of_text("/side x", commands.rows({}, true, false))
	expect(blocked).to_be(nil)
	local explicit_blocked = commands.of_text("/zeron:side x", commands.rows({}, true, false))
	expect(explicit_blocked).to_be(nil)
	local unsent = commands.of_text("/side x", commands.rows({}, false, true))
	expect(unsent).to_be("side")
end)

test("side question atom slicing keeps Unicode offsets across namespaced commands and whitespace", function()
	local app = mount("side_handoff_fixture.luau")
	local raw = "/zeron:side \n\t café token tail  "
	local atoms = {
		{ id = "command", from = 0, to = 11, data = {} },
		{ id = "mention", from = 20, to = 25, data = { link = "linked-mention" } },
		{ id = "trailing", from = 29, to = 31, data = {} },
	}
	app:set_state("test_side_slice", { raw = raw, atoms = atoms })
	app:command("slice_question_atoms")
	local kept = app:state("test_side_slice")
	expect(#kept).to_be(1)
	expect(kept[1].from).to_be(5)
	expect(kept[1].to).to_be(10)
	expect(kept[1].data.link).to_be("linked-mention")
	expect(atoms[2].from).to_be(20)
end)
