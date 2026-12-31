local function chat(): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 700)
	app:command("go_s2")
	app:frames(30)
	expect(app:state("chat_model")).to_be("sonnet")
	return app
end

local function pick_opus(): any
	local app = chat()
	app:click('role:button "Model"')
	app:frames(20)
	app:click(".folded")
	app:frames(30)
	app:click('role:option "Opus"')
	app:frames(20)
	expect(app:state("chat_model_switch_open_page")).to_be(true)
	expect(app:state("chat_model")).to_be("sonnet")
	return app
end

test("workspace rail: accepting a model switch applies the pending choice", function()
	local app = pick_opus()
	app:click('role:button "Yes, switch to Opus"')
	app:frames(20)
	expect(app:state("chat_model_switch_open_page")).to_be(false)
	expect(app:state("chat_model")).to_be("opus")
	expect(app:error()).to_be(nil)
end)

test("workspace rail: cancelling a model switch keeps the original and reopens the picker", function()
	local app = pick_opus()
	app:click('role:button "Cancel"')
	app:frames(20)
	expect(app:state("chat_model_switch_open_page")).to_be(false)
	expect(app:state("chat_model")).to_be("sonnet")
	expect(app:tree(".folded")).never.to_contain(" hidden")
	expect(app:has('role:option "Sonnet"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("workspace rail: account usage stays in the picker, not on the composer", function()
	local app = chat()
	app:set_state("agents.on_device", { [""] = { ["claude-code"] = {
		{ id = "a1", email = "wing@example.test", active = true, windows = { { label = "5h", used = 0.34 } } },
	} } })
	app:frames(10)
	expect(app:has("#model-picker-usage")).to_be(false)
	app:click('role:button "Model"')
	app:frames(20)
	expect(app:tree("#model-picker-account")).to_contain("34%")
	expect(app:error()).to_be(nil)
end)

test("workspace rail: model confirmation uses the selected locale and Escape cancels", function()
	local app = pick_opus()
	app:set_state("settings_language", "zh-Hans")
	app:frames(12)
	expect(app:has('role:dialog "切换模型？"')).to_be(true)
	expect(app:has('role:button "是，切换到 Opus"')).to_be(true)
	app:key("Escape")
	app:frames(20)
	expect(app:state("chat_model_switch_open_page")).to_be(false)
	expect(app:state("chat_model")).to_be("sonnet")
	app:set_state("settings_language", "en")
	expect(app:error()).to_be(nil)
end)
