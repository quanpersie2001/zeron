-- Picking another model on a chat with history asks first: "Switch model?"
-- (the next response rereads the chat) or "Switch provider?" (the new agent
-- starts from a text copy of it). Yes lands the pick; 1 or Enter says yes
-- (Enter on a focused option, that option), 2 or Escape no.

local ds = require("@ds")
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

local function fmt(msg: string, args: { [string]: any }?): string
	return (string.gsub(msg, "{(%w+)}", function(key: string): string
		local v = if args then args[key] else nil
		return if v == nil then "" else tostring(v)
	end))
end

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
	-- (An agent alone, "<agent>/": a profile with no model of its own, or a
	-- chat with none.)
	local from_label = if from then from.label elseif string.sub(from_value or "", -1) == "/" then agent_name(string.sub(from_value :: string, 1, -2)) else (from_value or "")
	local to_label = if to then to.label elseif string.sub(value, -1) == "/" then agent_name(string.sub(value, 1, -2)) else value
	local from_agent = if from then from.harness else string.match(from_value or "", "^([^/]+)/")
	local to_agent = if to then to.harness else string.match(value, "^([^/]+)/")
	if from_agent ~= to_agent then
		local a, b = agent_name(from_agent), agent_name(to_agent)
		return {
			value = value,
			title = "Switch provider?",
			lead = fmt("{to} starts from a text copy of this chat", { to = to_label }),
			body = fmt(
				"{to} has never seen this chat. The {from} session is closed; on your next message the conversation so far is handed to {to} as plain text. Tool results, open files and {from}'s cache are not carried over.",
				{ from = a, to = b }
			),
			yes = fmt("Yes, switch to {to}", { to = to_label }),
			yes_detail = fmt("Same chat, same tab. A divider marks where {from} stopped.", { from = a }),
			no = fmt("No, keep {from}", { from = a }),
			no_detail = fmt("Keep {from} for this chat.", { from = a }),
			note = `Provider changed from {a} to {b}.`,
			note_hint = `{a} session closed. The messages above were handed to {b} as text on the next turn; {a}'s tool results and file state were not carried.`,
		}
	end
	local body = if to_agent == "claude-code"
		then fmt("This conversation is cached for the current model. Switching to {to} means the full history gets re-read on your next message.", { to = to_label })
		elseif to_agent == "codex" then "Changing models mid-conversation will degrade performance. Context may automatically compact."
		else fmt("Changing models mid-conversation may degrade performance. Switching to {to} means the full history gets re-read on your next message.", { to = to_label })
	local hint = if to_agent == "claude-code"
		then "Changing models mid-conversation drops the prompt cache. The full history is re-read on the next message."
		elseif to_agent == "codex" then "Changing models mid-conversation will degrade performance. Context may automatically compact."
		else "Changing models mid-conversation may degrade performance. The full history is re-read on the next message."
	return {
		value = value,
		title = "Switch model?",
		lead = "Your next response will be slower and use more tokens",
		body = body,
		yes = fmt("Yes, switch to {to}", { to = to_label }),
		yes_detail = "Applies to this chat only.",
		no = "No, go back",
		no_detail = fmt("Keep {from} for this chat.", { from = from_label }),
		note = `Model changed from {from_label} to {to_label}.`,
		note_hint = hint,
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
		return asking:get() or ask_for(nil, "")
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
	local function keys(e: any): boolean
		if e.key == "1" or e.key == "Enter" then
			yes()
			return true
		elseif e.key == "2" then
			no()
			return true
		end
		return false
	end
	local function option(id: string, number: string, title: () -> string, detail: () -> string, on_click: () -> ()): Node
		local function own_keys(e: any): boolean
			if e.key == "Enter" then
				on_click()
				return true
			end
			return keys(e)
		end
		return ui.button {
			id = id,
			w_full = true,
			px = "$space.2",
			py = "$space.2",
			gap = "$space.2",
			items = "start",
			rounded = "$zeron.menu.row_radius",
			bg = "#00000000",
			hover = { bg = "$hover" },
			focus = { bg = "$hover", outline = 0 },
			label = title,
			on_click = on_click,
			on_key = own_keys,
			ui.text { number, w = 16, shrink = 0, color = "$text.disabled" },
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$zeron.space.hair",
				ui.text { title, color = "$text.primary", wrap = true, text_size = "$font.size.md" },
				ui.text { detail, color = "$text.tertiary", wrap = true, text_size = "$font.size.sm" },
			},
		}
	end
	return take,
		ds.Dialog {
			open = open,
			title = function(): string
				return now().title
			end,
			cancel = false,
			size = "sm",
			ui.column {
				id = "model-switch",
				w_full = true,
				on_key = keys,
				ui.text {
					function(): string
						return now().lead
					end,
					mt = "$zeron.space.tight",
					color = "$warning",
					wrap = true,
					text_size = "$font.size.md",
				},
				ui.text {
					function(): string
						return now().body
					end,
					mt = "$space.2",
					color = "$text.secondary",
					wrap = true,
					text_size = "$font.size.md",
				},
				ui.div { w_full = true, h = 1, mt = "$space.3", bg = "$border" },
				ui.column {
					w_full = true,
					mt = "$space.2",
					gap = "$zeron.space.hair",
					option("model-switch-yes", "1.", function(): string
						return now().yes
					end, function(): string
						return now().yes_detail
					end, yes),
					option("model-switch-no", "2.", function(): string
						return now().no
					end, function(): string
						return now().no_detail
					end, no),
				},
				ui.text {
					"1 · 2 choose · ↵ confirm · esc cancel",
					mt = "$space.2",
					color = "$text.disabled",
					text_size = "$font.size.xs",
				},
			},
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
