local MAIN = "#main-compose >> role:textbox"
local OPEN = '#session-lanes >> role:button "Open side chat Looking at the tests"'

for _, tabs in { 1, 2 } do
	test(`submitted side creation survives closing its slot with {tabs} panel tabs`, function()
		local app = mount("lane_close_fixture.luau")
		app:resize(1600, 1100)
		app:frames(30)
		app:set_state("settings_close_panel_with_last_tab", tabs == 1)
		if tabs == 2 then app:click(OPEN); app:frames(30) end
		app:command("main_composer")
		app:command("delay_create_reply")
		app:frames(20)
		app:fill(MAIN, "/side submitted question")
		app:key("Enter")
		app:frames(30)
		local panel = app:state("panel_sessions")["chat:chat-1"]
		expect(#panel.tabs).to_be(tabs)
		local slot = panel.active
		local id = nil
		for _, tab in panel.tabs do if tab.id == slot then id = tab.chat end end
		expect(id ~= nil).to_be(true)
		expect(app:state("calls")).never.to_contain("send:")
		app:command("close_lane")
		app:frames(30)
		local before = #app:state("test_close_watches")
		app:command("release_create_reply")
		app:frames(30)
		for index, row in app:state("test_close_reply_watches") do
			if index > before then expect(row.slot == slot and row.id == id).to_be(false) end
		end
		local calls = app:state("calls")
		expect(calls).to_contain(`send:{id}:submitted question:fresh`)
		local _, count = string.gsub(calls, "send:", "")
		expect(count).to_be(1)
		app:command("reopen_submitted_side")
		app:frames(30)
		local reopened = app:state("panel_sessions")["chat:chat-1"]
		expect(reopened.active).never.to_be(slot)
		local _, after = string.gsub(app:state("calls"), "send:", "")
		expect(after).to_be(1)
		expect(app:error()).to_be(nil)
	end)
end
