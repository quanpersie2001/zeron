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
	for line in app:tree():gmatch("[^\n]+") do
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
	expect(app:state("agent_env_calls")).to_contain("put name=PLAIN was=<nil> value=plain-new secret=false")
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
	expect(app:state("agent_env_calls")).to_contain("put name=TOKEN was=<nil> value=<nil> secret=true")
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
