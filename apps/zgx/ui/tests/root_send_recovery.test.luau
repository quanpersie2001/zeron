local BOX = 'role:textbox "Message"'
local RETRY = '#transcript >> role:button "Not delivered — send again"'
for _, layout in { "root", "v2", "rail" } do
	for _, newer in { false, true } do
		test(`root first-send recovery {layout} newer={newer}`, function()
			local app = mount("root_send_recovery_fixture.luau")
			app:resize(1200, 800)
			app:set_state("root_recovery_layout", layout)
			app:command("go_home")
			app:frames(30)
			app:type(BOX, "Recover the original prompt")
			app:command("root_recovery_file")
			app:key("Enter")
			app:frames(30)
			if newer then app:command("root_recovery_newer") end
			app:command("root_recovery_fail")
			app:frames(30)
			app:command("root_recovery_read")
			expect(app:has(RETRY)).to_be(true)
			expect(app:text(BOX)).to_be(if newer then "Keep my newer draft" else "")
			local original = app:state("root_recovery_request") :: any
			expect(original.attachments[1].path).to_be("/tmp/original.txt")
			local rows = app:state("root_recovery_rows") :: any
			expect(#rows).to_be(1)
			expect(rows[1].text).to_contain("Recover the original prompt")
			expect(rows[1].attachments[1].path).to_be("/tmp/original.txt")
			local cargo = app:state("root_recovery_cargo") :: any
			expect(#cargo).to_be(if newer then 1 else 0)
			if newer then expect(cargo[1].path).to_be("/tmp/newer.txt") end
			app:click(RETRY)
			app:frames(30)
			app:command("root_recovery_read")
			expect(app:state("root_recovery_retries")).to_be(1)
			expect(app:has(RETRY)).to_be(false)
			expect(#(app:state("root_recovery_rows") :: any)).to_be(1)
			expect(app:text(BOX)).to_be(if newer then "Keep my newer draft" else "")
			expect(app:error()).to_be(nil)
		end)
	end
end

for _, layout in { "root", "v2", "rail" } do
	test(`root creation recovery preserves newer drafts {layout}`, function()
		local app = mount("root_send_recovery_fixture.luau")
		app:resize(1200, 800)
		app:set_state("root_recovery_layout", layout)
		app:set_state("root_recovery_creation", true)
		app:command("go_home")
		app:frames(30)
		app:type(BOX, "Recover the original prompt")
		app:command("root_recovery_file")
		app:key("Enter")
		app:frames(30)
		app:command("root_recovery_newer")
		app:command("root_recovery_create_fail")
		app:frames(30)
		expect(app:text(BOX)).to_be("Keep my newer draft\n\nRecover the original prompt")
		app:command("root_recovery_read")
		local cargo = app:state("root_recovery_cargo") :: any
		expect(#cargo).to_be(2)
		expect(cargo[1].path).to_be("/tmp/newer.txt")
		expect(cargo[2].path).to_be("/tmp/original.txt")
		expect(app:error()).to_be(nil)
	end)
end

for _, layout in { "root", "v2", "rail" } do
	test(`root creation recovery after navigation preserves both drafts {layout}`, function()
		local app = mount("root_send_recovery_fixture.luau")
		app:resize(1200, 800)
		app:set_state("root_recovery_layout", layout)
		app:set_state("root_recovery_creation", true)
		app:command("go_home")
		app:frames(30)
		app:type(BOX, "Recover the original prompt")
		app:command("root_recovery_file")
		app:key("Enter")
		app:frames(30)
		app:command("go_s2")
		app:frames(30)
		app:command("root_recovery_newer")
		app:command("root_recovery_create_fail")
		app:frames(30)
		expect(app:text(BOX)).to_be("Keep my newer draft")
		app:command("root_recovery_read")
		local cargo = app:state("root_recovery_cargo") :: any
		expect(#cargo).to_be(1)
		expect(cargo[1].path).to_be("/tmp/newer.txt")
		app:command("go_home")
		app:frames(30)
		expect(app:text(BOX)).to_be("Recover the original prompt")
		app:command("root_recovery_read")
		cargo = app:state("root_recovery_cargo") :: any
		expect(#cargo).to_be(1)
		expect(cargo[1].path).to_be("/tmp/original.txt")
		expect(app:error()).to_be(nil)
	end)
end
