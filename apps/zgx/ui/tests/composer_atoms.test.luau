local Atoms = require("@ds/composer_atoms")

test("composer atoms: same compares copied data in both directions and ignores presentation styles", function()
	local a: { Atoms.AtomEntry } = {
		{ id = "chip", from = 0, to = 4, data = { kind = "attachment", label = "file", cargo_id = "cargo" } },
	}
	local b: { Atoms.AtomEntry } = {
		{ id = "chip", from = 0, to = 4, data = { kind = "attachment", label = "file", cargo_id = "cargo" }, style = { weight = "bold" } },
	}
	expect(Atoms.same(a, b)).to_be(true)
	expect(Atoms.same(b, a)).to_be(true)
	local data = assert(b[1].data)
	data.label = "other"
	expect(Atoms.same(a, b)).to_be(false)
	expect(Atoms.same(b, a)).to_be(false)
	data.label = "file"
	data.link = "zeron-attachment:1"
	expect(Atoms.same(a, b)).to_be(false)
	expect(Atoms.same(b, a)).to_be(false)
	b[1].data = nil
	expect(Atoms.same(a, b)).to_be(false)
	expect(Atoms.same(b, a)).to_be(false)
end)
