local PAGE = "#page"

local function settle(app: any)
	app:frames(30)
end

local function open(): any
	local app = mount("agent_env_fixture.luau")
	app:resize(900, 700)
	settle(app)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	local tree = if scope == "" then app:tree() else app:tree(scope)
	for line in tree:gmatch("[^\n]+") do
		if line:find(text, 1, true) and not line:find(" hidden", 1, true) then
			return true
		end
	end
	return false
end

local function dialog_open(app: any, title: string): boolean
	local found, tree = pcall(function(): string
		return app:tree(`role:dialog "{title}"`)
	end)
	if not found then
		return false
	end
	for line in tree:gmatch("[^\n]+") do
		if line:find(`dialog "{title}"`, 1, true) then
			return line:find(" hidden", 1, true) == nil
		end
	end
	return false
end

local function field_value(app: any, scope: string, label: string): string?
	local line = app:tree(scope):match(`[^\n]*textbox "{label}"[^\n]*`)
	if not line then
		return nil
	end
	return line:match('="([^"]*)"')
end

local function control_disabled(app: any, scope: string, text: string): boolean
	for line in app:tree(scope):gmatch("[^\n]+") do
		if line:find(text, 1, true) then
			return line:find("disabled", 1, true) ~= nil
		end
	end
	return false
end

local function open_add(app: any): string
	app:click(`{PAGE} >> role:button "Add variable"`)
	settle(app)
	return 'role:dialog "Add variable"'
end

local function save(app: any, dialog: string)
	app:click(`{dialog} >> role:button "Save"`)
	settle(app)
end

test("a variable can be added", function()
	local app = open()
	local dialog = open_add(app)
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(app:tree(`{dialog} >> role:switch "Secret"`)).never.to_contain("unchecked")
	expect(shows(app, dialog, "Kept on this device and never shown again.")).to_be(true)
	app:fill(`{dialog} >> role:textbox "Name"`, "API_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "a-secret-value")
	save(app, dialog)
	expect(app:state("agent_env_calls")).to_contain("put name=API_KEY was=<nil> value=a-secret-value secret=true")
	expect(dialog_open(app, "Add variable")).to_be(false)
	expect(shows(app, PAGE, "API_KEY")).to_be(true)
	expect(string.find(app:tree(), "a-secret-value", 1, true)).to_be(nil)
	expect(app:error()).to_be_nil()
end)

test("adding a variable marks the patch as an add", function()
	local app = open()
	local dialog = open_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "ADD_MARK")
	app:fill(`{dialog} >> role:textbox "Value"`, "marked")
	save(app, dialog)
	expect(app:state("agent_env_calls")).to_contain("put name=ADD_MARK was=<nil> value=marked secret=true add=true")
	expect(app:error()).to_be_nil()
end)

test("a plain variable's value can be edited", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Edit PLAIN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	expect(dialog_open(app, "Edit variable")).to_be(true)
	expect(field_value(app, dialog, "Name")).to_be("PLAIN")
	expect(field_value(app, dialog, "Value")).to_be("plain-old")
	app:fill(`{dialog} >> role:textbox "Value"`, "plain-new")
	save(app, dialog)
	expect(app:state("agent_env_calls")).to_contain("put name=PLAIN was=PLAIN value=plain-new secret=false")
	expect(dialog_open(app, "Edit variable")).to_be(false)
	expect(shows(app, PAGE, "plain-new")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a secret variable edited without its value sends no value", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Edit TOKEN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	expect(field_value(app, dialog, "Name")).to_be("TOKEN")
	expect(field_value(app, dialog, "Value")).to_be("")
	expect(shows(app, dialog, "Leave empty to keep it")).to_be(true)
	save(app, dialog)
	expect(app:state("agent_env_calls")).to_contain("put name=TOKEN was=TOKEN value=<nil> secret=true")
	expect(dialog_open(app, "Edit variable")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("a secret variable can be renamed without sending its value", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Edit TOKEN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:fill(`{dialog} >> role:textbox "Name"`, "NEW_TOKEN")
	save(app, dialog)
	expect(app:state("agent_env_calls")).to_contain("put name=NEW_TOKEN was=TOKEN value=<nil> secret=true")
	expect(shows(app, PAGE, "NEW_TOKEN")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Edit NEW_TOKEN"`)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a secret variable turned plain without a value is stopped", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Edit TOKEN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:click(`{dialog} >> role:switch "Secret"`)
	settle(app)
	save(app, dialog)
	expect(dialog_open(app, "Edit variable")).to_be(true)
	expect(shows(app, dialog, "Enter the value again to show it.")).to_be(true)
	expect(app:state("agent_env_calls")).to_be("")
	expect(app:error()).to_be_nil()
end)

test("a refused variable keeps the dialog and what was typed", function()
	local app = open()
	app:command("agent_env.refused")
	local dialog = open_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "REFUSED_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "typed-value")
	save(app, dialog)
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(shows(app, dialog, "That name is already taken.")).to_be(true)
	expect(field_value(app, dialog, "Name")).to_be("REFUSED_KEY")
	expect(app:state("agent_env_calls")).to_contain("put name=REFUSED_KEY")
	expect(app:error()).to_be_nil()
end)

test("a lost connection saving a variable keeps the dialog and toasts", function()
	local app = open()
	app:command("agent_env.offline")
	local dialog = open_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "OFFLINE_KEY")
	save(app, dialog)
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(shows(app, "", "Couldn't save that")).to_be(true)
	expect(field_value(app, dialog, "Name")).to_be("OFFLINE_KEY")
	expect(app:error()).to_be_nil()
end)

test("a variable form locks while its save is pending", function()
	local app = open()
	app:command("agent_env.pending")
	local dialog = open_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "PENDING_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "pending-value")
	app:click(`{dialog} >> role:button "Save"`)
	app:frames(5)
	expect(control_disabled(app, dialog, 'textbox "Name"')).to_be(true)
	expect(control_disabled(app, dialog, 'textbox "Value"')).to_be(true)
	expect(control_disabled(app, dialog, 'switch "Secret"')).to_be(true)
	expect(control_disabled(app, dialog, 'button "Cancel"')).to_be(true)
	expect(control_disabled(app, dialog, 'button "Save"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a variable can be removed after confirming", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Remove PLAIN"`)
	settle(app)
	local dialog = 'role:dialog "Remove PLAIN?"'
	expect(dialog_open(app, "Remove PLAIN?")).to_be(true)
	app:click(`{dialog} >> role:button "Remove"`)
	settle(app)
	expect(app:state("agent_env_calls")).to_contain("remove:PLAIN")
	expect(app:has(`{PAGE} >> role:button "Edit PLAIN"`)).to_be(false)
	expect(shows(app, PAGE, "TOKEN")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a variable row shows a stored problem", function()
	local app = open()
	app:set_state("agent_env_items", {
		{ name = "PATH", secret = false, value = "x", problem = "reserved_name" },
	})
	app:frames(10)
	expect(shows(app, PAGE, "Zeron sets PATH itself.")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a variable row shows a stored signed-in problem", function()
	local app = open()
	app:set_state("agent_env_items", {
		{ name = "CURSOR_API_KEY", secret = true, problem = "use_sign_in" },
	})
	app:frames(10)
	expect(shows(app, PAGE, "This agent signs in through Accounts. CURSOR_API_KEY")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a variable row shows a secret that couldn't be read", function()
	local app = open()
	app:set_state("agent_env_items", {
		{ name = "API_TOKEN", secret = true, problem = "secret_unreadable" },
	})
	app:frames(10)
	expect(shows(app, PAGE, "Zeron couldn't read API_TOKEN, so this agent won't start.")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a secret variable's row shows only fixed dots", function()
	local app = open()
	local dialog = open_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "LONG_SECRET")
	app:fill(`{dialog} >> role:textbox "Value"`, "abcdefghijklmnopqrst")
	save(app, dialog)
	expect(shows(app, PAGE, "LONG_SECRET")).to_be(true)
	expect(shows(app, PAGE, "••••••••")).to_be(true)
	expect(shows(app, PAGE, "•••••••••")).to_be(false)
	expect(string.find(app:tree(), "abcdefghijklmnopqrst", 1, true)).to_be(nil)
	expect(app:error()).to_be_nil()
end)

local SETTINGS_PAGE = "#settings-page"
local SETTINGS_NAV = "#settings-nav"

local function shell_agent(id: string, name: string, mark: string): any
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

local function open_settings(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	app:click(`{SETTINGS_NAV} >> role:tab "Providers"`)
	app:frames(30)
	return app
end

local function open_runtime(app: any, name: string)
	app:click(`{SETTINGS_PAGE} >> role:button "{name} settings"`)
	app:frames(30)
	app:click(`{SETTINGS_PAGE} >> role:tab "Runtime"`)
	app:frames(30)
end

local function put_shell_agents(app: any, list: { any })
	app:set_state("agents", { state = "ready", list = list })
	app:frames(20)
end

local function env_calls(app: any): { string }
	local out = {}
	for _, c in (app:state("settings_stub_calls") :: any) or {} do
		if string.find(c, ":env:", 1, true) then
			table.insert(out, c)
		end
	end
	return out
end

local function env_call_count(app: any): number
	return #env_calls(app)
end

local function launch_load_count(app: any): number
	local n = 0
	for _, c in (app:state("settings_stub_calls") :: any) or {} do
		if c == "settings.engine:GetAgentLaunch:claude-code:here" then
			n += 1
		end
	end
	return n
end

local function has_env_call(app: any, tail: string): boolean
	for _, c in env_calls(app) do
		if string.find(c, tail, 1, true) then
			return true
		end
	end
	return false
end

local function open_runtime_add(app: any): string
	app:click(`{SETTINGS_PAGE} >> role:button "Add variable"`)
	settle(app)
	return 'role:dialog "Add variable"'
end

local function fill_add(app: any, dialog: string, name: string, value: string)
	app:fill(`{dialog} >> role:textbox "Name"`, name)
	app:fill(`{dialog} >> role:textbox "Value"`, value)
	save(app, dialog)
end

local function env_form_key(app: any): string
	return "claude-code|"
		.. app:state("settings_agent_runtime_device_claude-code")
		.. "|"
		.. tostring(app:state("settings_agent_runtime_env_epoch_claude-code"))
end

test("runtime variable add sends the environment patch", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	expect(shows(app, SETTINGS_PAGE, "PLAIN")).to_be(true)
	expect(shows(app, SETTINGS_PAGE, "TOKEN")).to_be(true)
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "NEW_KEY", "new-value")
	expect(has_env_call(app, "settings.engine:SetAgentLaunch:claude-code:env:put:>NEW_KEY:set:true:here")).to_be(true)
	expect(dialog_open(app, "Add variable")).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "NEW_KEY")).to_be(true)
	expect(string.find(app:tree(), "new-value", 1, true)).to_be(nil)
	expect(app:error()).to_be_nil()
end)

test("runtime variable edit sends the environment patch", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:click(`{SETTINGS_PAGE} >> role:button "Edit PLAIN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:fill(`{dialog} >> role:textbox "Value"`, "plain-new")
	save(app, dialog)
	expect(has_env_call(app, "settings.engine:SetAgentLaunch:claude-code:env:put:PLAIN>PLAIN:set:false:here")).to_be(true)
	expect(dialog_open(app, "Edit variable")).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "plain-new")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable rename sends the old name", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:click(`{SETTINGS_PAGE} >> role:button "Edit TOKEN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:fill(`{dialog} >> role:textbox "Name"`, "NEW_TOKEN")
	save(app, dialog)
	expect(has_env_call(app, "settings.engine:SetAgentLaunch:claude-code:env:put:TOKEN>NEW_TOKEN:keep:true:here")).to_be(true)
	expect(dialog_open(app, "Edit variable")).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "NEW_TOKEN")).to_be(true)
	expect(app:has(`{SETTINGS_PAGE} >> role:button "Edit NEW_TOKEN"`)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable remove sends the environment patch", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:click(`{SETTINGS_PAGE} >> role:button "Remove PLAIN"`)
	settle(app)
	local dialog = 'role:dialog "Remove PLAIN?"'
	app:click(`{dialog} >> role:button "Remove"`)
	settle(app)
	expect(has_env_call(app, "settings.engine:SetAgentLaunch:claude-code:env:remove:PLAIN:here")).to_be(true)
	expect(app:has(`{SETTINGS_PAGE} >> role:button "Edit PLAIN"`)).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "TOKEN")).to_be(true)
	expect(app:error()).to_be_nil()
end)

local function expect_add_refusal(name: string, value: string, message: string)
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local before = env_call_count(app)
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, name, value)
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(shows(app, dialog, message)).to_be(true)
	expect(env_call_count(app)).to_be(before + 1)
	expect(app:error()).to_be_nil()
end

test("runtime variable bad name refusal uses the variable's name", function()
	expect_add_refusal("BAD_NAME", "x", "“BAD_NAME” isn't a variable name.")
end)

test("runtime variable reserved name refusal uses the variable's name", function()
	expect_add_refusal("RESERVED_NAME", "x", "Zeron sets RESERVED_NAME itself.")
end)

test("runtime variable sign-in name refusal uses the variable's name", function()
	expect_add_refusal("SIGN_IN_NAME", "x", "Add SIGN_IN_NAME in Accounts instead.")
end)

test("runtime variable signed-in name refusal says the agent signs in through Accounts", function()
	expect_add_refusal("SIGNED_IN_NAME", "x", "This agent signs in through Accounts. SIGNED_IN_NAME")
end)

test("runtime variable sign-in name refusal on Codex points to Accounts", function()
	local app = open_settings()
	put_shell_agents(app, { shell_agent("codex", "Codex", "openai") })
	open_runtime(app, "Codex")
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "SIGN_IN_NAME", "x")
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(shows(app, dialog, "Add SIGN_IN_NAME in Accounts instead.")).to_be(true)
	expect(shows(app, dialog, "its own login")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("runtime variable for the config directory points to its field", function()
	expect_add_refusal("CLAUDE_CONFIG_DIR", "/x", "Set CLAUDE_CONFIG_DIR with Config directory")
end)

test("runtime variable bad value refusal uses its text", function()
	expect_add_refusal("LONG_VALUE", "bad_value", "That value can't be used.")
end)

test("runtime variable bad value refusal belongs to the value field", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local key = env_form_key(app)
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "LONG_VALUE", "bad_value")
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(app:state(`{key}_env_name_error`)).to_be("")
	expect(app:state(`{key}_env_value_error`)).to_be("That value can't be used.")
	expect(app:error()).to_be_nil()
end)

test("runtime variable the secret store refused belongs to the value field", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local key = env_form_key(app)
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "NOT_STORED", "not_stored")
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(app:state(`{key}_env_name_error`)).to_be("")
	expect(app:state(`{key}_env_value_error`)).to_be(
		"Zeron couldn't store NOT_STORED securely, so nothing was saved. Try again."
	)
	expect(app:error()).to_be_nil()
end)

test("runtime variable refused by a locked Keychain says so", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local key = env_form_key(app)
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "LOCKED", "locked")
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(app:state(`{key}_env_value_error`)).to_be(
		"The Keychain is locked or doesn't let Zeron in, so LOCKED wasn't saved. Unlock it and try again."
	)
	expect(app:error()).to_be_nil()
end)

test("runtime variable unknown refusal uses the existing save failure", function()
	expect_add_refusal("IO_ERROR", "couldnt", "Couldn't save that")
end)

test("runtime variable too many refusal uses its text", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "TOO_MANY", "x")
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(shows(app, dialog, "That's as many as an agent takes.")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable duplicate refusal on rename uses the variable's name", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:click(`{SETTINGS_PAGE} >> role:button "Edit PLAIN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:fill(`{dialog} >> role:textbox "Name"`, "TOKEN")
	save(app, dialog)
	expect(dialog_open(app, "Edit variable")).to_be(true)
	expect(shows(app, dialog, "There's already a TOKEN.")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable needing a value uses its text", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:click(`{SETTINGS_PAGE} >> role:button "Edit TOKEN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:click(`{dialog} >> role:switch "Secret"`)
	settle(app)
	save(app, dialog)
	expect(dialog_open(app, "Edit variable")).to_be(true)
	expect(shows(app, dialog, "Enter the value again to show it.")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable adding a duplicate is refused inline and sends nothing", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local before = env_call_count(app)
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "PLAIN", "another-value")
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(shows(app, dialog, "There's already a PLAIN.")).to_be(true)
	expect(env_call_count(app)).to_be(before)
	expect(app:error()).to_be_nil()
end)

test("runtime variable changed elsewhere reloads and says so", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local before = launch_load_count(app)
	app:click(`{SETTINGS_PAGE} >> role:button "Edit TOKEN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:command("settings_stub.env_elsewhere")
	app:fill(`{dialog} >> role:textbox "Name"`, "NEW_TOKEN")
	save(app, dialog)
	expect(dialog_open(app, "Edit variable")).to_be(true)
	expect(shows(app, dialog, "This variable changed somewhere else. Reload to see it.")).to_be(true)
	expect(launch_load_count(app)).to_be(before + 1)
	expect(app:error()).to_be_nil()
end)

test("runtime variable save does not disturb a half-typed binary path", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local binary = `{SETTINGS_PAGE} >> role:textbox "Binary path"`
	app:command("settings_stub.refuse_next")
	app:fill(binary, "/typed/claude")
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "TYPED_KEY", "typed-value")
	expect(has_env_call(app, "put:>TYPED_KEY:set:true")).to_be(true)
	expect(app:text(binary)).to_be("/typed/claude")
	expect(app:error()).to_be_nil()
end)

test("runtime variable list follows the device and an open dialog closes", function()
	local app = open_settings()
	put_shell_agents(app, { shell_agent("codex", "Codex", "openai") })
	open_runtime(app, "Codex")
	local dialog = open_runtime_add(app)
	expect(dialog_open(app, "Add variable")).to_be(true)
	app:fill(`{dialog} >> role:textbox "Name"`, "LOCAL_TYPED")
	app:set_state("agents", { state = "ready", target = "box", list = { shell_agent("codex", "Codex", "openai") } })
	app:frames(40)
	expect(dialog_open(app, "Add variable")).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "BOX_VAR")).to_be(true)
	expect(shows(app, SETTINGS_PAGE, "box-value")).to_be(true)
	local box_dialog = open_runtime_add(app)
	expect(field_value(app, box_dialog, "Name")).to_be("")
	app:set_state("agents", { state = "ready", list = { shell_agent("codex", "Codex", "openai") } })
	app:frames(40)
	expect(dialog_open(app, "Add variable")).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "BOX_VAR")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("runtime variable draft is cleared when the page closes", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local key = env_form_key(app)
	local dialog = open_runtime_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "DRAFT_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "draft-only-secret")
	expect(app:state(`{key}_env_form_value`)).to_be("draft-only-secret")
	app:set_state("settings_providers_view", "agents")
	app:frames(40)
	expect(dialog_open(app, "Add variable")).to_be(false)
	expect(app:state(`{key}_env_form_name`)).to_be("")
	expect(app:state(`{key}_env_form_value`)).to_be("")
	expect(app:error()).to_be_nil()
end)

test("runtime variable list follows the agent", function()
	local app = open_settings()
	put_shell_agents(app, { shell_agent("claude-code", "Claude Code", "claude"), shell_agent("pi", "Pi", "pi") })
	open_runtime(app, "Claude Code")
	expect(shows(app, SETTINGS_PAGE, "PLAIN")).to_be(true)
	app:click(`{SETTINGS_PAGE} >> "Providers"`)
	app:frames(30)
	open_runtime(app, "Pi")
	expect(shows(app, SETTINGS_PAGE, "PI_TOKEN")).to_be(true)
	expect(shows(app, SETTINGS_PAGE, "PLAIN")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("runtime variable leaving mid save does not leave the dialog stuck", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local dialog = open_runtime_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "AWAY_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "away-value")
	app:set_state("settings_stub_launch_save_wait", true)
	app:click(`{dialog} >> role:button "Save"`)
	app:frames(5)
	expect(has_env_call(app, "settings.engine:SetAgentLaunch:claude-code:env:put:>AWAY_KEY:set:true:here")).to_be(true)
	app:set_state("settings_providers_view", "agents")
	app:frames(20)
	expect(dialog_open(app, "Add variable")).to_be(false)
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	open_runtime(app, "Claude Code")
	expect(dialog_open(app, "Add variable")).to_be(false)
	expect(shows(app, SETTINGS_PAGE, "AWAY_KEY")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable an old save reply does not close a new draft", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	local dialog = open_runtime_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "FIRST_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "first-value")
	app:set_state("settings_stub_launch_save_wait", true)
	app:click(`{dialog} >> role:button "Save"`)
	app:frames(5)
	app:set_state("settings_providers_view", "agents")
	app:frames(40)
	open_runtime(app, "Claude Code")
	dialog = open_runtime_add(app)
	app:fill(`{dialog} >> role:textbox "Name"`, "SECOND_KEY")
	app:fill(`{dialog} >> role:textbox "Value"`, "second-value")
	app:command("settings_stub.answer_launch_save")
	app:frames(30)
	expect(dialog_open(app, "Add variable")).to_be(true)
	expect(field_value(app, dialog, "Name")).to_be("SECOND_KEY")
	expect(field_value(app, dialog, "Value")).to_be("second-value")
	expect(shows(app, SETTINGS_PAGE, "FIRST_KEY")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable saves wait their turn and a failed first does not block the next", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:set_state("settings_stub_launch_save_wait", true)
	app:command("settings_stub.refuse_next")
	app:click(`{SETTINGS_PAGE} >> role:button "Remove TOKEN"`)
	settle(app)
	app:click('role:dialog "Remove TOKEN?" >> role:button "Remove"')
	app:frames(10)
	expect(env_call_count(app)).to_be(1)
	app:set_state("settings_stub_launch_save_wait", true)
	app:click(`{SETTINGS_PAGE} >> role:button "Edit PLAIN"`)
	settle(app)
	local dialog = 'role:dialog "Edit variable"'
	app:fill(`{dialog} >> role:textbox "Value"`, "plain-new")
	app:click(`{dialog} >> role:button "Save"`)
	app:frames(10)
	expect(env_call_count(app)).to_be(1)
	app:command("settings_stub.answer_launch_save")
	app:frames(10)
	expect(env_call_count(app)).to_be(2)
	app:command("settings_stub.answer_launch_save")
	app:frames(20)
	expect(shows(app, SETTINGS_PAGE, "plain-new")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("runtime variable outdated shows the device update and one save toast", function()
	local app = open_settings()
	open_runtime(app, "Claude Code")
	app:set_state("settings_stub_launch_mode", "outdated")
	local dialog = open_runtime_add(app)
	fill_add(app, dialog, "OUTDATED_KEY", "x")
	app:frames(30)
	expect(shows(app, SETTINGS_PAGE, "Update Zeron on this computer to change this.")).to_be(true)
	expect(app:has(`{SETTINGS_PAGE} >> role:textbox "Binary path"`)).to_be(false)
	local toasts = 0
	for _, t in (app:state("ds_toasts") :: any) or {} do
		if type(t.title) == "string" and string.find(t.title, "Couldn't save that", 1, true) then
			toasts += 1
		end
	end
	expect(toasts).to_be(1)
	expect(app:error()).to_be_nil()
end)
