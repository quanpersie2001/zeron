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
	expect(parsed("/zeron:side x")).to_be("-|-")
end)

test("side is hidden in a child thread and available in an unsent side composer", function()
	local blocked = commands.of_text("/side x", commands.rows({}, true, false))
	expect(blocked).to_be(nil)
	local unsent = commands.of_text("/side x", commands.rows({}, false, true))
	expect(unsent).to_be("side")
end)
