-- Picking another model on a chat with history asks first: "Switch model?"
-- (the next response rereads the chat) or a provider switch (a text copy).

local ds = require("@ds")
local locale = require("@ds/locale")
local store = require("@app/screens/chat/store")

local M = {}

-- What's being asked: the pick, its words, and the divider wording a host that
-- supports one can use. Zeron's host makes provider dividers itself; it doesn't
-- take a custom model-change divider.
export type Ask = {
	value: string,
	title: string,
	lead: string,
	body: string,
	yes: string,
	yes_detail: string,
	no: string,
	no_detail: string,
	note: string,
	note_hint: string,
}

local function model_of(value: string?): any
	for _, m in store.catalog:peek().models do
		if m.value == value then
			return m
		end
	end
	return nil
end
local function agent_name(id: string?): string
	for _, h in store.catalog:peek().harnesses do
		if h.id == id then
			return h.label
		end
	end
	return id or ""
end

-- Whether a chat holds anything an agent would read again: more than the
-- transcript's own dividers, a handoff counting. (`loaded` false: its
-- transcript not come yet, which counts too.)
function M.has_history(messages: { any }, running: boolean?, loaded: boolean?): boolean
	if running or loaded == false then
		return true
	end
	for _, m in messages do
		if (m.role ~= "system" and m.role ~= "switch" and m.role ~= "origin") or m.line == "handoff" or m.handoff == true then
			return true
		end
	end
	return false
end

local function ask_for(from_value: string?, value: string): Ask
	local from, to = model_of(from_value), model_of(value)
	local a = if from then from.harness else string.match(from_value or "", "^([^/]+)/")
	local b = if to then to.harness else string.match(value, "^([^/]+)/")
	local from_label = if from then from.label else agent_name(a)
	local to_label = if to then to.label else agent_name(b)
	local args = { from = from_label, to = to_label, from_agent = agent_name(a), to_agent = agent_name(b) }
	local provider = a ~= b
	local kind = if provider then "provider" else "model"
	local function words(name: string): string return locale.s(`workspace.model_switch.{name}`, args) end
	return {
		value = value, title = words(`{kind}_title`), lead = words(`{kind}_lead`),
		body = words(if provider then "provider_body" elseif b == "codex" then "codex_body" else "model_body"),
		yes = words("yes"), yes_detail = words("yes_detail"), no = words("no"), no_detail = words("no_detail"),
		note = words(`{kind}_note`), note_hint = words(`{kind}_body`),
	}
end

function M.note(from_value: string?, value: string): { note: string, note_hint: string }
	local a = ask_for(from_value, value)
	return { note = a.note, note_hint = a.note_hint }
end

-- For a composer: `current()`, the model it has; `history()`, whether its chat
-- has anything to reread (nil on a new chat: nothing asks); `land(value, ask)`,
-- a pick answered yes; `back()`, answered no (2 or Escape), the picker again.
-- `active()` gates interception to writes made while the picker is open: the
-- stock picker writes its model state directly, unlike the fork's picker, so
-- the composer puts a small state proxy in front of it.
function M.use(key: string, opts: { current: () -> string?, history: () -> boolean?, land: (value: string, ask: Ask?) -> (), back: (() -> ())?, active: (() -> boolean)? }): ((value: string) -> boolean, Node)
	local open = ui.state(`chat_model_switch_open_{key}`, false)
	local asking = ui.state(`chat_model_switch_{key}`, nil :: Ask?)
	local answered = false
	local was_open = open:peek()
	ui.effect(function()
		local now = open:get()
		if now then
			answered = false
		elseif was_open and not answered and opts.back then
			-- (Out of the dialog's own close: the picker opening inside an Escape there hangs.)
			ui.after(0, opts.back)
		end
		was_open = now
	end)
	local function take(value: string): boolean
		local from = opts.current()
		if (opts.active and opts.active() ~= true) or opts.history() ~= true or from == value or from == nil then
			return false
		end
		asking:set(ask_for(from, value))
		open:set(true)
		return true
	end
	local function now(): Ask
		local a = asking:get()
		return ask_for(opts.current(), if a then a.value else "")
	end
	local function yes()
		local a = asking:peek()
		answered = true
		open:set(false)
		if a then
			opts.land(a.value, a)
		end
	end
	local function no()
		open:set(false)
	end
	return take, ds.Dialog {
		open = open, size = "sm",
		title = function(): string return now().title end,
		body = function(): string return now().lead .. "\n\n" .. now().body end,
		confirm = { label = function(): string return now().yes end, on_click = yes },
		cancel = locale.t("common.cancel"),
	}

end

-- The stock picker writes the state it is given before its caller hears the
-- pick. This gives it a shadow state instead, so a pick that needs the dialog
-- never touches the chat's real model first: yes copies it across; no puts the
-- shadow (and the effort the picker's fit may have changed) back.
function M.bridge(key: string, opts: any): (any, Node)
	local shadow = ui.state(`chat_model_picker_shadow_{key}`, opts.model:peek())
	local pending = ui.state(`chat_model_switch_pending_{key}`, nil :: string?)
	local pending_effort = ui.state(`chat_model_switch_effort_{key}`, nil :: string?)
	local take, dialog
	local function restore()
		if pending:peek() == nil then
			return
		end
		pending:set(nil)
		ui.batch(function()
			shadow:set(opts.model:peek())
			if opts.effort then
				opts.effort:set(pending_effort:peek())
			end
		end)
		pending_effort:set(nil)
	end
	take, dialog = M.use(key, {
		current = function(): string?
			return opts.model:peek()
		end,
		history = opts.history,
		land = function(value: string, ask: Ask?)
			pending:set(nil)
			pending_effort:set(nil)
			opts.model:set(value)
			if opts.land then
				opts.land(value, ask)
			end
		end,
		back = function()
			restore()
			if opts.back then
				opts.back()
			end
		end,
	})

	-- The chat's model into the picker. While a pick is being asked about, the
	-- shadow keeps that pick until it is answered.
	ui.effect(function()
		local value = opts.model:get()
		if pending:peek() == nil and shadow:peek() ~= value then
			shadow:set(value)
		end
	end)
	-- A write only the picker makes (a session sync above already equals the
	-- real model): straight through, unless the dialog takes it first.
	ui.effect(function()
		local value = shadow:get()
		if value == nil or value == opts.model:peek() or value == pending:peek() then
			return
		end
		if take(value) then
			pending:set(value)
			pending_effort:set(if opts.effort then opts.effort:peek() else nil)
		else
			opts.model:set(value)
		end
	end)
	return shadow, dialog
end

return M
