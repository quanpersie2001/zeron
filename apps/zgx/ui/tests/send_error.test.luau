test("a failed send explains why in plain text without changing its retry", function()
	local app = mount("send_error_fixture.luau")
	app:resize(900, 600)
	local retry = '#transcript >> role:button "Not delivered — send again"'
	local reason = "Provider refused [redacted]. [Details](https://example.com/)"
	local function publish(waiting: string, send_error: string?)
		app:set_state("test_send_error_messages", {
			{ id = "failed-prompt", role = "user", text = "Hello", waiting = waiting, send_error = send_error },
		})
		app:frames(30)
	end

	publish("failed", reason)
	expect(app:has(retry)).to_be(true)
	expect(app:tree("#transcript")).to_contain(reason)
	app:click(retry)
	expect(app:state("test_send_error_retry")).to_be("failed-prompt")

	publish("failed", "Upload no longer exists")
	expect(app:tree("#transcript")).to_contain("Upload no longer exists")
	expect(app:tree("#transcript")).never.to_contain(reason)

	publish("failed", nil)
	expect(app:has(retry)).to_be(true)
	expect(app:tree("#transcript")).never.to_contain("Upload no longer exists")

	publish("sending", reason)
	expect(app:has(retry)).to_be(false)
	expect(app:tree("#transcript")).never.to_contain(reason)
	expect(app:error()).to_be(nil)
end)
