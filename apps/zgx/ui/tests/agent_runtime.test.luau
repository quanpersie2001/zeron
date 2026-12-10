local PAGE = "#settings-page"
local NAV = "#settings-nav"

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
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

local function call_count(app: any, entry: string): number
	local n = 0
	for _, c in calls(app) do
		n += if c == entry then 1 else 0
	end
	return n
end

local function call_place(app: any, entry: string): number
	for i, c in calls(app) do
		if c == entry then
			return i
		end
	end
	return 0
end

local function toast_has(app: any, text: string): boolean
	for _, t in (app:state("ds_toasts") :: any) or {} do
		if type(t.title) == "string" and string.find(t.title, text, 1, true) then
			return true
		end
	end
	return false
end

local function visible(app: any, scope: string, text: string): boolean
	for line in app:tree(scope):gmatch("[^\n]+") do
		if line:find(text, 1, true) and not line:find(" hidden", 1, true) then
			return true
		end
	end
	return false
end

local function agent(id: string, name: string, mark: string): any
	return {
		id = id,
		name = name,
		mark = mark,
		installed = true,
		can_install = true,
		enabled = true,
		version = "1.0.0",
		installing = false,
		login = "idle",
		accounts = {},
	}
end

local function open(with_cloud: boolean?): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	if with_cloud then
		app:command("cloud_stub.offer")
	end
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "Providers"`)
	app:frames(30)
	return app
end

local function settings(app: any, name: string)
	app:click(`{PAGE} >> role:button "{name} settings"`)
	app:frames(30)
end

local function runtime(app: any, name: string)
	settings(app, name)
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(30)
end

local function put_agents(app: any, list: { any })
	app:set_state("agents", { state = "ready", list = list })
	app:frames(20)
end

local function cloud(app: any)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "Cloud"')
	app:frames(30)
end

test("runtime tabs show for Claude on General first, and not for an unsupported agent or Cloud", function()
	local app = open(true)
	settings(app, "Claude Code")
	expect(app:has(`{PAGE} >> role:tab "General"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:tab "Runtime"`)).to_be(true)
	expect(shows(app, PAGE, "Native subagents")).to_be(true)
	expect(call_count(app, "settings.engine:GetAgentLaunch:claude-code:here")).to_be(0)
	app:click(`{PAGE} >> "Providers"`)
	app:frames(30)
	put_agents(app, { agent("muse", "Muse Code", "muse") })
	settings(app, "Muse Code")
	expect(app:has(`{PAGE} >> role:tab "Runtime"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:tab "General"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:tab "Models"`)).to_be(true)
	expect(call_count(app, "settings.engine:GetAgentLaunch:muse:here")).to_be(0)
	app:click(`{PAGE} >> "Providers"`)
	app:frames(30)
	cloud(app)
	settings(app, "Codex")
	expect(app:has(`{PAGE} >> role:tab "Runtime"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:tab "General"`)).to_be(false)
	expect(call_count(app, "settings.engine:GetAgentLaunch:codex:cloud")).to_be(0)
end)

test("runtime switches back to General when the device becomes Cloud", function()
	local app = open(true)
	runtime(app, "Claude Code")
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	cloud(app)
	expect(app:has(`{PAGE} >> role:tab "Runtime"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(false)
	expect(shows(app, PAGE, "Native subagents")).to_be(true)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "MacBook Pro"')
	app:frames(30)
	expect(app:has(`{PAGE} >> role:tab "Runtime"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(false)
	expect(shows(app, PAGE, "Native subagents")).to_be(true)
end)

test("runtime loads and shows the launch values and notes", function()
	local app = open(false)
	runtime(app, "Claude Code")
	expect(asked(app, "settings.engine:GetAgentLaunch:claude-code:here")).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Launch arguments"`)).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("")
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("")
	expect(shows(app, PAGE, "Using /usr/local/bin/claude · 2.1.0")).to_be(true)
	expect(shows(app, PAGE, "Applies from each chat's next message")).to_be(true)
	expect(shows(app, PAGE, "Values in Claude's own settings.json")).to_be(true)
end)

test("runtime file notice says a newer Zeron saved the settings", function()
	local app = open(false)
	app:set_state("settings_stub_launch_file", "newer")
	runtime(app, "Claude Code")
	expect((app:state("settings_agent_runtime_view_claude-code") :: any).file).to_be("newer")
	expect(app:has(`{PAGE} >> "These settings were saved by a newer Zeron, so this one isn't using them. Update Zeron to change them."`)).to_be(true)
end)

test("runtime file notice says unreadable settings use the defaults", function()
	local app = open(false)
	app:set_state("settings_stub_launch_file", "unreadable")
	runtime(app, "Claude Code")
	expect(app:has(`{PAGE} >> "Zeron couldn't read this agent's saved settings, so it's using the defaults."`)).to_be(true)
end)

test("runtime file notice says reset settings were copied aside", function()
	local app = open(false)
	app:set_state("settings_stub_launch_file", "reset")
	runtime(app, "Claude Code")
	expect(app:has(`{PAGE} >> "Zeron couldn't use this agent's saved settings. It kept a copy and is using the defaults."`)).to_be(true)
end)

test("runtime file notice is absent without a file state", function()
	local app = open(false)
	runtime(app, "Claude Code")
	expect(app:has(`{PAGE} >> "These settings were saved by a newer Zeron, so this one isn't using them. Update Zeron to change them."`)).to_be(false)
	expect(app:has(`{PAGE} >> "Zeron couldn't read this agent's saved settings, so it's using the defaults."`)).to_be(false)
	expect(app:has(`{PAGE} >> "Zeron couldn't use this agent's saved settings. It kept a copy and is using the defaults."`)).to_be(false)
end)

test("runtime file notice clears after a save reply without one", function()
	local app = open(false)
	app:set_state("settings_stub_launch_file", "reset")
	runtime(app, "Claude Code")
	expect(app:has(`{PAGE} >> "Zeron couldn't use this agent's saved settings. It kept a copy and is using the defaults."`)).to_be(true)
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/custom/claude")
	app:key("Enter")
	app:frames(20)
	expect(app:has(`{PAGE} >> "Zeron couldn't use this agent's saved settings. It kept a copy and is using the defaults."`)).to_be(false)
end)

test("runtime Enter saves the binary path with the engine params and shows the saved view", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/custom/claude")
	app:key("Enter")
	app:frames(20)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:binary:/custom/claude:here")).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/custom/claude")
	expect(shows(app, PAGE, "Using /custom/claude · 9.9.9")).to_be(true)
end)

test("runtime clearing the binary path sends an empty patch and returns to the automatic one", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/custom/claude")
	app:key("Enter")
	app:frames(20)
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "")
	app:key("Enter")
	app:frames(20)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:binary::here")).to_be(true)
	expect(shows(app, PAGE, "Using /usr/local/bin/claude · 2.1.0")).to_be(true)
end)

test("runtime the binary clear button saves an empty path once, not the edited text first", function()
	local app = open(false)
	runtime(app, "Claude Code")
	local binary = `{PAGE} >> role:textbox "Binary path"`
	app:fill(binary, "/custom/claude")
	app:key("Enter")
	app:frames(20)
	app:fill(binary, "/edited/claude")
	app:click(`{PAGE} >> role:button "Clear"`)
	app:frames(20)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:binary:/edited/claude:here")).to_be(0)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:binary::here")).to_be(1)
	expect(app:text(binary)).to_be("")
	expect(shows(app, PAGE, "Using /usr/local/bin/claude · 2.1.0")).to_be(true)
end)

test("runtime the binary clear button saves when the field wasn't focused", function()
	local app = open(false)
	runtime(app, "Claude Code")
	local binary = `{PAGE} >> role:textbox "Binary path"`
	app:fill(binary, "/custom/claude")
	app:key("Enter")
	app:frames(20)
	app:click(`{PAGE} >> role:textbox "Launch arguments"`)
	app:click(`{PAGE} >> role:button "Clear"`)
	app:frames(20)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:binary::here")).to_be(1)
	expect(app:text(binary)).to_be("")
end)

test("runtime launch arguments save on blur", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Launch arguments"`, "--chrome")
	app:click(`{PAGE} >> role:textbox "Binary path"`)
	app:frames(20)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:args:--chrome:here")).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--chrome")
end)

test("runtime shows each validation error under its field", function()
	local app = open(false)
	runtime(app, "Claude Code")
	local binary = `{PAGE} >> role:textbox "Binary path"`
	local args = `{PAGE} >> role:textbox "Launch arguments"`
	local function bad_binary(text: string, message: string)
		app:fill(binary, text)
		app:key("Enter")
		app:frames(15)
		expect(shows(app, PAGE, message)).to_be(true)
	end
	local function bad_args(text: string, message: string)
		app:fill(args, text)
		app:click(binary)
		app:frames(15)
		expect(shows(app, PAGE, message)).to_be(true)
	end
	bad_binary("claude", "Use a full path, like /usr/local/bin/claude.")
	bad_binary("/missing/claude", "There's no file there.")
	bad_binary("/noexec/claude", "That file can't be run.")
	bad_binary("/" .. string.rep("a", 510), "That's too long.")
	bad_binary("/couldnt/claude", "Couldn't save that.")
	bad_args('--foo "bar', "A quote isn't closed.")
	bad_args("--foo | cat", "No pipes, redirects or variables")
	bad_args("foo", "“foo” isn't an option.")
	bad_args("--resume", "Zeron sets --resume itself.")
	bad_args("--" .. string.rep("a", 510), "That's too long.")
	bad_args("--couldnt", "Couldn't save that.")
end)

test("runtime keeps the typed text after a validation error", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "claude")
	app:key("Enter")
	app:frames(15)
	expect(shows(app, PAGE, "Use a full path, like /usr/local/bin/claude.")).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("claude")
end)

test("runtime keeps the typed text when the connection is lost", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:command("settings_stub.refuse_next")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/custom/claude")
	app:key("Enter")
	app:frames(15)
	expect(toast_has(app, "Couldn't save that")).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/custom/claude")
	expect(shows(app, PAGE, "Use a full path, like /usr/local/bin/claude.")).to_be(false)
	app:click(`{PAGE} >> role:textbox "Binary path"`)
	app:key("Enter")
	app:frames(15)
	expect(app:state("settings_agent_runtime_binary_saved_claude-code")).to_be("/custom/claude")
end)

test("runtime shows the version warning quietly after saving", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/noversion/claude")
	app:key("Enter")
	app:frames(15)
	expect(shows(app, PAGE, "Saved. Zeron couldn't read its version.")).to_be(true)
end)

test("runtime says an outdated device must update instead of showing fields", function()
	local app = open(false)
	settings(app, "Claude Code")
	app:set_state("settings_stub_launch_mode", "outdated")
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(30)
	expect(shows(app, PAGE, "Update Zeron on this computer to change this.")).to_be(true)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(false)
	expect(app:has(`{PAGE} >> role:textbox "Launch arguments"`)).to_be(false)
end)

test("runtime a failed load uses the providers unavailable state and Try again reloads", function()
	local app = open(false)
	settings(app, "Claude Code")
	app:set_state("settings_stub_launch_mode", "fail_once")
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(30)
	expect(shows(app, PAGE, "Couldn't check this computer for agents")).to_be(true)
	app:click(`{PAGE} >> role:button "Try again"`)
	app:frames(30)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(shows(app, PAGE, "Using /usr/local/bin/claude · 2.1.0")).to_be(true)
end)

test("runtime switching devices resets and loads that device's values", function()
	local app = open(false)
	put_agents(app, { agent("codex", "Codex", "openai") })
	runtime(app, "Codex")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/local/codex")
	app:key("Enter")
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/local/codex")
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "devbox"')
	app:frames(40)
	expect(asked(app, "settings.engine:GetAgentLaunch:codex:box")).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/opt/codex/bin/codex")
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--remote")
	expect(shows(app, PAGE, "Using /opt/codex/bin/codex · 9.0.0")).to_be(true)
	expect(shows(app, PAGE, "Sent to devbox through Zeron's servers.")).to_be(true)
end)

test("runtime switching agents does not mix their values", function()
	local app = open(false)
	put_agents(app, { agent("claude-code", "Claude Code", "claude"), agent("pi", "Pi", "pi") })
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/custom/claude")
	app:key("Enter")
	app:frames(20)
	app:click(`{PAGE} >> "Providers"`)
	app:frames(30)
	runtime(app, "Pi")
	expect(asked(app, "settings.engine:GetAgentLaunch:pi:here")).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("")
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--no-skills")
	expect(shows(app, PAGE, "Using /usr/local/bin/pi · 0.4.0")).to_be(true)
	expect(shows(app, PAGE, "Using /custom/claude")).to_be(false)
end)

test("runtime a save reply keeps text typed meanwhile", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/custom/claude")
	app:key("Enter")
	app:frames(5)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:binary:/custom/claude:here")).to_be(true)
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/edited/claude")
	app:set_state("settings_agent_runtime_args_claude-code", "--typed")
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/edited/claude")
	expect(app:state("settings_agent_runtime_binary_saved_claude-code")).to_be("/custom/claude")
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--typed")
	expect(shows(app, PAGE, "Using /custom/claude · 9.9.9")).to_be(true)
end)

test("runtime opening a page reloads behind the last view", function()
	local app = open(false)
	runtime(app, "Claude Code")
	expect(call_count(app, "settings.engine:GetAgentLaunch:claude-code:here")).to_be(1)
	app:click(`{PAGE} >> "Providers"`)
	app:frames(30)
	app:command("settings_stub.launch_elsewhere")
	app:set_state("settings_stub_launch_get_wait", true)
	settings(app, "Claude Code")
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(5)
	expect(call_count(app, "settings.engine:GetAgentLaunch:claude-code:here")).to_be(2)
	expect(app:has(`{PAGE} >> role:textbox "Binary path"`)).to_be(true)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("")
	expect(shows(app, PAGE, "Using /usr/local/bin/claude · 2.1.0")).to_be(true)
	app:command("settings_stub.answer_launch_get")
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/elsewhere/claude")
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--elsewhere")
	expect(shows(app, PAGE, "Using /elsewhere/claude · 3.0.0")).to_be(true)
end)

test("runtime typing during a quiet reload survives its reply", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:click(`{PAGE} >> "Providers"`)
	app:frames(30)
	app:command("settings_stub.launch_elsewhere")
	app:set_state("settings_stub_launch_get_wait", true)
	settings(app, "Claude Code")
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(20)
	expect(call_count(app, "settings.engine:GetAgentLaunch:claude-code:here")).to_be(2)
	app:set_state("settings_agent_runtime_binary_claude-code", "/typed/claude")
	app:fill(`{PAGE} >> role:textbox "Launch arguments"`, "--typed")
	app:command("settings_stub.answer_launch_get")
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/typed/claude")
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--typed")
	expect(app:state("settings_agent_runtime_binary_saved_claude-code")).to_be("/elsewhere/claude")
	expect(app:state("settings_agent_runtime_args_saved_claude-code")).to_be("--elsewhere")
end)

test("runtime an older load reply does not undo a saved value", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:click(`{PAGE} >> "Providers"`)
	app:frames(30)
	app:set_state("settings_stub_launch_get_wait", true)
	settings(app, "Claude Code")
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(20)
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(`{PAGE} >> role:textbox "Launch arguments"`, "--chrome")
	app:click(`{PAGE} >> role:textbox "Binary path"`)
	app:frames(5)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:args:--chrome:here")).to_be(true)
	app:command("settings_stub.answer_launch_save")
	app:frames(10)
	expect(app:state("settings_agent_runtime_args_saved_claude-code")).to_be("--chrome")
	app:command("settings_stub.answer_launch_get")
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--chrome")
	expect(app:state("settings_agent_runtime_args_saved_claude-code")).to_be("--chrome")
end)

test("runtime a refused save after leaving toasts and stays on return", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(`{PAGE} >> role:textbox "Launch arguments"`, "--resume")
	app:click(`{PAGE} >> "Providers"`)
	app:frames(10)
	expect(asked(app, "settings.engine:SetAgentLaunch:claude-code:args:--resume:here")).to_be(true)
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(toast_has(app, "Launch arguments: Zeron sets --resume itself.")).to_be(true)
	settings(app, "Claude Code")
	app:click(`{PAGE} >> role:tab "Runtime"`)
	app:frames(30)
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--resume")
	expect(shows(app, PAGE, "Zeron sets --resume itself.")).to_be(true)
end)

test("runtime shows a saved binary problem until the path is edited", function()
	local app = open(false)
	app:command("settings_stub.launch_not_found")
	runtime(app, "Claude Code")
	expect(app:text(`{PAGE} >> role:textbox "Binary path"`)).to_be("/missing/claude")
	expect(shows(app, PAGE, "There's no file there.")).to_be(true)
	expect(shows(app, PAGE, "Using /missing/claude")).to_be(false)
	app:fill(`{PAGE} >> role:textbox "Binary path"`, "/fixed/claude")
	app:frames(5)
	expect(shows(app, PAGE, "There's no file there.")).to_be(false)
	expect(shows(app, PAGE, "Using /missing/claude")).to_be(false)
end)

test("runtime commits while a save is in flight are sent in order", function()
	local app = open(false)
	runtime(app, "Claude Code")
	local args = `{PAGE} >> role:textbox "Launch arguments"`
	local binary = `{PAGE} >> role:textbox "Binary path"`
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(args, "--chrome")
	app:click(binary)
	app:frames(5)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:args:--chrome:here")).to_be(1)
	app:fill(args, "")
	app:click(binary)
	app:frames(5)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:args::here")).to_be(0)
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:args:--chrome:here")).to_be(1)
	expect(call_count(app, "settings.engine:SetAgentLaunch:claude-code:args::here")).to_be(1)
	expect(call_place(app, "settings.engine:SetAgentLaunch:claude-code:args:--chrome:here") < call_place(app, "settings.engine:SetAgentLaunch:claude-code:args::here")).to_be(true)
	expect(app:state("settings_agent_runtime_args_saved_claude-code")).to_be("")
	expect(app:text(args)).to_be("")
end)

test("runtime typing the saved value back clears a refusal", function()
	local app = open(false)
	runtime(app, "Claude Code")
	local args = `{PAGE} >> role:textbox "Launch arguments"`
	app:fill(args, "--resume")
	app:click(`{PAGE} >> role:textbox "Binary path"`)
	app:frames(15)
	expect(shows(app, PAGE, "Zeron sets --resume itself.")).to_be(true)
	app:fill(args, "")
	app:frames(5)
	expect(shows(app, PAGE, "Zeron sets --resume itself.")).to_be(false)
end)

test("runtime a late refusal is only a toast after switching devices", function()
	local app = open(false)
	put_agents(app, { agent("codex", "Codex", "openai") })
	runtime(app, "Codex")
	local args = `{PAGE} >> role:textbox "Launch arguments"`
	local binary = `{PAGE} >> role:textbox "Binary path"`
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(args, "--resume")
	app:click(binary)
	app:frames(5)
	expect(asked(app, "settings.engine:SetAgentLaunch:codex:args:--resume:here")).to_be(true)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "devbox"')
	app:frames(40)
	expect(app:text(args)).to_be("--remote")
	app:fill(args, "--box")
	app:click(binary)
	app:frames(15)
	expect(app:text(args)).to_be("--box")
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(toast_has(app, "Launch arguments: Zeron sets --resume itself.")).to_be(true)
	expect(shows(app, PAGE, "Zeron sets --resume itself.")).to_be(false)
	expect(app:text(args)).to_be("--box")
end)

test("runtime a queued commit keeps its own device", function()
	local app = open(false)
	put_agents(app, { agent("codex", "Codex", "openai") })
	runtime(app, "Codex")
	local args = `{PAGE} >> role:textbox "Launch arguments"`
	local binary = `{PAGE} >> role:textbox "Binary path"`
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(args, "--chrome")
	app:click(binary)
	app:frames(5)
	app:fill(args, "--queued")
	app:click(binary)
	app:frames(5)
	expect(call_count(app, "settings.engine:SetAgentLaunch:codex:args:--queued:here")).to_be(0)
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "devbox"')
	app:frames(40)
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(asked(app, "settings.engine:SetAgentLaunch:codex:args:--queued:here")).to_be(true)
	expect(asked(app, "settings.engine:SetAgentLaunch:codex:args:--queued:box")).to_be(false)
	expect(app:text(args)).to_be("--remote")
end)

test("runtime a field save reply does not bring back a removed variable", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:set_state("settings_stub_launch_save_wait", true)
	app:fill(`{PAGE} >> role:textbox "Launch arguments"`, "--chrome")
	app:click(`{PAGE} >> role:textbox "Binary path"`)
	app:frames(5)
	app:click(`{PAGE} >> role:button "Remove PLAIN"`)
	app:frames(10)
	app:click('role:dialog "Remove PLAIN?" >> role:button "Remove"')
	app:frames(15)
	expect(app:has(`{PAGE} >> role:button "Edit PLAIN"`)).to_be(false)
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(app:text(`{PAGE} >> role:textbox "Launch arguments"`)).to_be("--chrome")
	expect(app:has(`{PAGE} >> role:button "Edit PLAIN"`)).to_be(false)
end)

test("runtime an older variable save reply does not replace a newer one", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:set_state("settings_stub_launch_save_wait", true)
	app:click(`{PAGE} >> role:button "Remove TOKEN"`)
	app:frames(10)
	app:click('role:dialog "Remove TOKEN?" >> role:button "Remove"')
	app:frames(10)
	app:set_state("settings_stub_launch_save_wait", true)
	app:click(`{PAGE} >> role:button "Edit PLAIN"`)
	app:frames(10)
	local dialog = 'role:dialog "Edit variable"'
	app:fill(`{dialog} >> role:textbox "Value"`, "plain-new")
	app:click(`{dialog} >> role:button "Save"`)
	app:frames(10)
	app:command("settings_stub.answer_last_launch_save")
	app:frames(15)
	expect(visible(app, `{PAGE} >> #setting-env_vars`, "plain-new")).to_be(true)
	app:command("settings_stub.answer_launch_save")
	app:frames(15)
	expect(visible(app, `{PAGE} >> #setting-env_vars`, "plain-new")).to_be(true)
	expect(visible(app, `{PAGE} >> #setting-env_vars`, "plain-old")).to_be(false)
end)

test("runtime the arguments placeholder follows the language", function()
	local app = open(false)
	runtime(app, "Claude Code")
	expect(shows(app, PAGE, "e.g. --chrome")).to_be(true)
	app:set_state("settings_language", "zh-Hans")
	app:frames(20)
	expect(shows(app, PAGE, "例如 --chrome")).to_be(true)
	expect(shows(app, PAGE, "e.g. --chrome")).to_be(false)
end)

test("runtime launch arguments carry no version warning state", function()
	local app = open(false)
	runtime(app, "Claude Code")
	app:fill(`{PAGE} >> role:textbox "Launch arguments"`, "--chrome")
	app:click(`{PAGE} >> role:textbox "Binary path"`)
	app:frames(15)
	local exists = pcall(function()
		app:state("settings_agent_runtime_args_warning_claude-code")
	end)
	expect(exists).to_be(false)
end)
