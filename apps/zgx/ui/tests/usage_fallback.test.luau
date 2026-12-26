local Usage = require("@account/usage_fallback")

local function account(id: string, active: boolean, used: number, resets: number?, extra: any?): any
	local row = {
		id = id,
		email = `{id}@example.com`,
		active = active,
		can_switch = true,
		fetched = 1000,
		windows = { { label = "5h", used = used, resets = resets } },
	}
	if extra then
		for k, v in extra do
			row[k] = v
		end
	end
	return row
end

test("usage fallback account evaluation is conservative and account-first", function()
	local now = 1000
	local full = account("full", true, 1, 1100)
	local free = account("free", false, 0.4, 1100)
	expect(Usage.evaluate({ full, free }, now).kind).to_be("offer")
	expect(Usage.evaluate({ full, free }, now).account.id).to_be("free")

	local other_full = account("other", false, 1, 1100)
	expect(Usage.evaluate({ full, other_full }, now).kind).to_be("exhausted")
	expect(Usage.evaluate({ account("active", true, 0.4, 1100), other_full }, now).kind).to_be("none")

	expect(Usage.evaluate({ account("expired", true, 1, 900) }, now).kind).to_be("none")
	expect(Usage.evaluate({ account("timeless", true, 1, nil) }, now).kind).to_be("none")
	expect(Usage.evaluate({ account("error", true, 1, 1100, { error = "usage unavailable" }) }, now).kind).to_be("none")

	local unswitchable = account("free", false, 0.4, 1100)
	unswitchable.can_switch = false
	expect(Usage.evaluate({ full, unswitchable }, now).kind).to_be("none")

	local pending = account("pending", false, 0, nil)
	pending.fetched = nil
	pending.windows = {}
	expect(Usage.evaluate({ full, pending }, now).kind).to_be("unknown")
end)

test("usage fallback provider accounts must match the default model's provider", function()
	local now = 1000
	local rows = {
		account("a", true, 1, 1100, { provider = "anthropic" }),
		account("b", false, 0.2, 1100, { provider = "anthropic" }),
		account("c", false, 0.2, 1100, { provider = "bedrock" }),
	}
	local matching = Usage.accounts_on({ ["claude-code"] = rows }, "claude-code", "anthropic")
	expect(#matching).to_be(2)
	expect(Usage.evaluate(matching, now).kind).to_be("offer")
	expect(Usage.evaluate(matching, now).account.id).to_be("b")
	local missing = Usage.accounts_on({ ["claude-code"] = rows }, "claude-code", "vertex")
	expect(#missing).to_be(0)
end)

local function settle(app: any)
	app:frames(30)
end

local function catalog_with_fallback(app: any, model: string)
	local catalog = table.clone((app:state("chat.catalog") or {}) :: any)
	catalog.complete = true
	catalog.usage_fallback = { harness = "claude-code", model = model }
	app:set_state("chat.catalog", catalog)
end

local function publish_accounts(app: any, rows: { any })
	app:set_state("agents.on_device", {
		[""] = {
			["claude-code"] = rows,
		},
	})
end

local function future(): number
	return 4102444800
end

local function seeding_app(): any
	local app = mount("chat_fixture.luau")
	app:resize(960, 760)
	local catalog = table.clone((app:state("chat.catalog") or {}) :: any)
	catalog.usage_fallback = nil
	app:set_state("chat.catalog", catalog)
	app:set_state("agents.on_device", {})
	app:set_state("chat_own_notice", nil)
	app:command("go_home")
	app:frames(8)
	return app
end

test("a brand new draft falls back only when every account is known exhausted", function()
	local app = seeding_app()
	local current = app:state("chat_model") or "opus"
	local target = if current == "sonnet" then "opus" else "sonnet"
	catalog_with_fallback(app, target)
	local remembered = ((app:state("chat_new_defaults") or {}) :: any).model
	publish_accounts(app, {
		account("full", true, 1, future()),
		account("also-full", false, 1, future()),
	})
	settle(app)
	expect(app:state("chat_model")).to_be(target)
	expect(((app:state("chat_new_defaults") or {}) :: any).model).to_be(remembered)
	local notice = app:state("chat_own_notice") :: any
	expect(notice and notice.key).to_be("chat.composer.usage_fallback_applied")
	expect(app:has('~"Usage is exhausted"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("a non-exhausted account is offered through the existing picker instead of falling back", function()
	local app = seeding_app()
	local current = app:state("chat_model") or "opus"
	catalog_with_fallback(app, if current == "sonnet" then "opus" else "sonnet")
	local opened = (app:state("chat.composer.open_model") or 0) :: number
	publish_accounts(app, {
		account("full", true, 1, future()),
		account("free", false, 0.2, future()),
	})
	settle(app)
	expect(app:state("chat_model")).to_be(current)
	local notice = app:state("chat_own_notice") :: any
	expect(notice and notice.key).to_be("chat.composer.usage_offer_account")
	expect(notice and notice.action_id).to_be("usage_accounts")
	app:click('role:button "Open Alerts"')
	settle(app)
	app:click('role:button "Choose account"')
	settle(app)
	local opened_now = ((app:state("chat.composer.open_model") or 0) :: number)
	expect(opened_now > opened).to_be(true)
	expect(app:has('role:option "Sonnet"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("usage fallback never replaces an explicit model pick", function()
	local app = seeding_app()
	settle(app)
	app:click('role:button "Model"')
	settle(app)
	app:click(".folded")
	settle(app)
	app:click('role:option "Sonnet"')
	app:frames(10)
	expect(app:state("chat_model")).to_be("sonnet")
	catalog_with_fallback(app, "opus")
	publish_accounts(app, { account("full", true, 1, future()) })
	settle(app)
	expect(app:state("chat_model")).to_be("sonnet")
	expect(app:state("chat_own_notice")).to_be(nil)
	expect(app:error()).to_be(nil)
end)

test("usage fallback leaves a draft alone once it has text", function()
	local app = seeding_app()
	local current = app:state("chat_model") or "opus"
	app:type('role:textbox "Message"', "Already written")
	app:frames(5)
	catalog_with_fallback(app, if current == "sonnet" then "opus" else "sonnet")
	publish_accounts(app, { account("full", true, 1, future()) })
	settle(app)
	expect(app:state("chat_model")).to_be(current)
	expect(app:state("chat_own_notice")).to_be(nil)
	expect(app:error()).to_be(nil)
end)

test("usage fallback leaves a draft alone once it carries an attachment", function()
	local app = seeding_app()
	local current = app:state("chat_model") or "opus"
	app:command("attach_passage")
	app:frames(5)
	catalog_with_fallback(app, if current == "sonnet" then "opus" else "sonnet")
	publish_accounts(app, { account("full", true, 1, future()) })
	settle(app)
	expect(app:state("chat_model")).to_be(current)
	expect(app:state("chat_own_notice")).to_be(nil)
	expect(app:error()).to_be(nil)
end)

test("unknown expired and missing usage never trigger the fallback", function()
	for _, row in {
		account("expired", true, 1, 0),
		account("timeless", true, 1, nil),
		account("error", true, 1, future(), { error = "usage unavailable" }),
	} do
		local app = seeding_app()
		local current = app:state("chat_model") or "opus"
		catalog_with_fallback(app, if current == "sonnet" then "opus" else "sonnet")
		publish_accounts(app, { row })
		settle(app)
		expect(app:state("chat_model")).to_be(current)
		expect(app:state("chat_own_notice")).to_be(nil)
		expect(app:error()).to_be(nil)
	end
end)


test("usage fallback uses the remote draft device's own accounts and catalog", function()
	local app = seeding_app()
	app:set_state("chat_device", "box")
	app:frames(5)
	local current = app:state("chat_model") or "opus"
	local target = if current == "sonnet" then "opus" else "sonnet"
	local catalog = table.clone((app:state("chat.catalog") or {}) :: any)
	catalog.complete = true
	catalog.device = "box"
	catalog.usage_fallback = { harness = "claude-code", model = target }
	app:set_state("chat.catalog", catalog)
	app:set_state("agents.on_device", {
		box = {
			["claude-code"] = { account("box-full", true, 1, future()) },
		},
	})
	settle(app)
	expect(app:state("chat_model")).to_be(target)
	local notice = app:state("chat_own_notice") :: any
	expect(notice and notice.key).to_be("chat.composer.usage_fallback_applied")
	expect(app:error()).to_be(nil)
end)


test("usage fallback never applies on Cloud", function()
	local app = seeding_app()
	app:set_state("chat_device", "cloud")
	app:frames(5)
	local current = app:state("chat_model") or "opus"
	local catalog = table.clone((app:state("chat.catalog") or {}) :: any)
	catalog.complete = true
	catalog.device = "cloud"
	catalog.usage_fallback = { harness = "claude-code", model = if current == "sonnet" then "opus" else "sonnet" }
	app:set_state("chat.catalog", catalog)
	app:set_state("agents.on_device", {
		cloud = {
			["claude-code"] = { account("cloud-full", true, 1, future()) },
		},
	})
	settle(app)
	expect(app:state("chat_model")).to_be(current)
	expect(app:state("chat_own_notice")).to_be(nil)
	expect(app:error()).to_be(nil)
end)

test("usage fallback ignores accounts belonging to another device", function()
	local app = seeding_app()
	local current = app:state("chat_model") or "opus"
	catalog_with_fallback(app, if current == "sonnet" then "opus" else "sonnet")
	app:set_state("agents.on_device", {
		box = {
			["claude-code"] = { account("full", true, 1, future()) },
		},
	})
	settle(app)
	expect(app:state("chat_model")).to_be(current)
	expect(app:state("chat_own_notice")).to_be(nil)
	expect(app:error()).to_be(nil)
end)

test("usage fallback never chooses a hidden or unavailable fallback model", function()
	for _, missing in { false, true } do
		local app = seeding_app()
		local current = app:state("chat_model") or "opus"
		local target = if current == "sonnet" then "opus" else "sonnet"
		local catalog = table.clone((app:state("chat.catalog") or {}) :: any)
		catalog.complete = true
		catalog.usage_fallback = { harness = "claude-code", model = if missing then "missing-model" else target }
		if not missing then
			local models = {}
			for _, row in catalog.models do
				local copy = table.clone(row)
				if copy.value == target then
					copy.hidden = true
				end
				table.insert(models, copy)
			end
			catalog.models = models
		end
		app:set_state("chat.catalog", catalog)
		publish_accounts(app, { account("full", true, 1, future()) })
		settle(app)
		expect(app:state("chat_model")).to_be(current)
		expect(app:state("chat_own_notice")).to_be(nil)
		expect(app:error()).to_be(nil)
	end
end)

test("usage fallback does not touch an existing chat", function()
	local app = mount("chat_fixture.luau")
	app:resize(960, 760)
	app:command("go_s2")
	app:frames(10)
	local current = app:state("chat_model")
	catalog_with_fallback(app, "opus")
	publish_accounts(app, { account("full", true, 1, future()) })
	settle(app)
	expect(app:state("chat_model")).to_be(current)
	expect(app:state("chat_own_notice")).to_be(nil)
	expect(app:error()).to_be(nil)
end)
