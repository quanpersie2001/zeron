local PAGE = "#settings-page"
local NAV = "#settings-nav"

local function open_with_models(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:set_state("settings_stub_usage_fallbacks", {})
	app:set_state("settings_usage_fallback_pref", { state = "idle", device = "", fallback = nil, file = nil })
	app:set_state("settings_usage_fallback_models", { state = "idle", device = "", key = "", rows = {} })
	app:set_state("settings_usage_fallback_choice", "")
	app:set_state("settings_usage_fallback_dirty", false)
	app:set_state("settings_usage_fallback_saving", false)
	app:set_state("settings_stub_models", {
		["|claude-code"] = {
			{ id = "opus", label = "Opus" },
			{ id = "sonnet", label = "Sonnet" },
		},
		["|codex"] = {
			{ id = "gpt-5.5", label = "GPT-5.5" },
		},
		["box|codex"] = {
			{ id = "gpt-box", label = "Box GPT" },
		},
	})
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "Providers"`)
	app:frames(30)
	return app
end

local function calls(app: any): { string }
	return (app:state("settings_stub_calls") :: any) or {}
end

local function asked(app: any, entry: string): boolean
	for _, c in calls(app) do
		if c == entry then
			return true
		end
	end
	return false
end

local function saved(app: any, device: string?): any
	return ((app:state("settings_stub_usage_fallbacks") or {}) :: any)[device or ""]
end

local function choose_device(app: any, label: string)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click(`role:menuitem "{label}"`)
	app:frames(30)
end

test("Providers' fallback model is opt-in, device-scoped, and saved through the versioned engine setting", function()
	local app = open_with_models()
	expect(app:has(`{PAGE} >> "Fallback model"`)).to_be(true)
	expect(app:has(`{PAGE} >> "Off"`)).to_be(true)
	expect(asked(app, "settings.engine:GetUsageFallback:")).to_be(true)
	expect(asked(app, "settings.engine:ListModels:claude-code:here")).to_be(false)

	app:click(`{PAGE} >> role:button "Fallback model"`)
	app:frames(10)
	expect(app:has('role:menuitem "Sonnet"')).to_be(true)
	app:click('role:menuitem "Sonnet"')
	app:frames(10)
	expect(asked(app, "settings.engine:SetUsageFallback:")).to_be(true)
	expect(saved(app).harness).to_be("claude-code")
	expect(saved(app).model).to_be("sonnet")

	choose_device(app, "devbox")
	expect(asked(app, "settings.engine:GetUsageFallback:box")).to_be(true)
	expect(saved(app, "box")).to_be(nil)
	app:click(`{PAGE} >> role:button "Fallback model"`)
	app:frames(10)
	app:click('role:menuitem "Box GPT"')
	app:frames(10)
	expect(saved(app, "box").harness).to_be("codex")
	expect(saved(app, "box").model).to_be("gpt-box")
	expect(saved(app).model).to_be("sonnet")
	expect(app:error()).to_be(nil)
end)

test("Providers hides the fallback model row on Cloud", function()
	local app = open_with_models()
	app:command("cloud_stub.offer")
	choose_device(app, "Cloud")
	expect(app:has(`{PAGE} >> "Fallback model"`)).to_be(false)
	expect(app:error()).to_be(nil)
end)
