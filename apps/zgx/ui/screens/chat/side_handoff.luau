--!strict

-- A lane owns its draft until the sibling tab accepts the handoff.
local Atoms = require("@ds/composer_atoms")
local locale = require("@ds/locale")
local lanes = require("@app/screens/chat/lanes")
local Shared = require("@app/screens/chat/shared")
local store = require("@app/screens/chat/store")
local Panel = require("@app/screens/panel/state")

local M = {}

-- The panel disposes the composer on both tab switches and closes. Only
-- removing the tab should discard its pending question.
ui.effect(function()
	for chat, handoff in lanes.handoff:get() do
		if not handoff.panel then continue end
		local open = false
		for _, tab in Panel.of(handoff.panel).tabs do
			if tab.chat == chat then open = true break end
		end
		if not open then lanes.handoff:set_key(chat, nil) end
	end
end)

local function same(a: any, b: any): boolean
	if a == b then
		return true
	end
	if type(a) ~= "table" or type(b) ~= "table" then
		return false
	end
	for k, v in a do
		if not same(v, b[k]) then
			return false
		end
	end
	for k in b do
		if a[k] == nil then
			return false
		end
	end
	return true
end
M.same = same

type Lane = {
	chat: string,
	home: () -> string?,
	draft: State<string>,
	atoms: State<{ Atoms.AtomEntry }>,
	quotes: State<{ [string]: string }>,
	settings: { [string]: State<any> },
	seeded: State<{ [string]: any }>,
	seed: State<{ [string]: any }?>,
	target: () -> string?,
	origin: () -> string?,
	notice: State<any>,
}

function M.question_atoms(raw: string, arg: string, atoms: { Atoms.AtomEntry }): { Atoms.AtomEntry }
	local start = string.match(raw, "^/[%w%./_:%-]+%s+()") or 1
	local shifted = Atoms.shift(atoms, -Atoms.char_len(string.sub(raw, 1, start - 1)))
	local kept, length = {}, Atoms.char_len(arg)
	for _, atom in shifted do
		if atom.from >= 0 and atom.to <= length then table.insert(kept, atom) end
	end
	return kept
end

-- Drafted picks belong to the next send; the saved session can still name
-- the previous model. Only carry permission/mode changes when they differ
-- from a known source value, so a display fallback never becomes Full.
function M.main_overrides(chat: string, settings: { [string]: State<any> }): { [string]: any }
	local overrides = table.clone(Shared.picks:peek()[chat] or {})
	local source = store.session:peek()
	if source and source.id == chat and source.configured == true then
		for _, key in { "model", "effort", "fast", "options", "access", "plan" } do
			local before = (source :: any)[key]
			if before == nil and (key == "fast" or key == "plan") then before = false end
			if before == nil and key == "options" then before = {} end
			local value = settings[key]:peek()
			if before ~= nil and not same(value, before) then overrides[key] = value end
		end
	end
	return overrides
end

function M.bind(lane: Lane)
	local chat = lane.chat
	local function open(arg: string?, submitted: boolean)
		-- Follow later source updates for inherited settings. Never copy a
		-- display fallback (in particular Full) as a user selection.
		local overrides: { [string]: any } = {}
		local seeded = lane.seeded:peek()
		for key, state in lane.settings do
			local value = state:peek()
			local before = seeded[key]
			if before == nil and (key == "fast" or key == "plan") then before = false end
			if not same(value, before) then overrides[key] = value end
		end
		local handoff: any = if arg or next(overrides) then { text = arg or "", send = arg ~= nil, overrides = overrides } else nil
		if arg then
			handoff.atoms = M.question_atoms(lane.draft:peek(), arg, Atoms.live(lane.atoms))
			handoff.quotes = lane.quotes:peek()
			handoff.cargo = {}
			for _, item in Shared.peek_cargo(chat) do
				local carried = table.clone(item)
				if carried.on_host then carried.device = carried.device or lane.origin() end
				table.insert(handoff.cargo, carried)
			end
		end
		if not lanes.takes_side(chat) or not lanes.new_side_chat(lane.home(), nil, { source = lanes.side_source(chat), handoff = handoff }) then
			lane.notice:set({ tone = "danger", text = locale.s("chat.lanes.couldnt_create"), dismissable = true })
			return
		end
		-- Completion already consumed just its token in the editor.
		if submitted then
			ui.batch(function()
				lane.draft:set("")
				lane.atoms:set({})
				if arg then
					lane.quotes:set({})
					Shared.take_cargo_of(chat)
				end
			end)
		end
	end

	-- on_host paths bypass upload. The initial place records the source
	-- device even after the user changes the destination or edits the draft.
	local file_notice = ui.computed(function(): string?
		if not lanes.unsent:get()[chat] then return nil end
		local device = lane.target()
		for _, item in Shared.cargo_of(chat) do
			local origin = item.device or lane.origin()
			if item.on_host and item.path and (not origin or origin ~= device) then
				return `{item.name or item.path} · {locale.s("panel.host_file.other_device")}`
			end
		end
		return nil
	end)

	local function resume(send: (string, boolean) -> ())
		if not lanes.handoff:peek()[chat] then return end
		ui.on_mount(function()
			local handoff = lanes.handoff:peek()[chat]
			if not handoff or handoff.panel then return end
			ui.batch(function()
				for key, value in handoff.overrides or {} do lane.settings[key]:set(value) end
				if not handoff.send then
					lanes.handoff:set_key(chat, nil)
					return
				end
				Atoms.apply(lane.draft, lane.atoms, handoff.text, handoff.atoms or {})
				lane.quotes:set(handoff.quotes or {})
				Shared.set_cargo_of(chat, handoff.cargo or {})
				-- The panel unmounts inactive tabs. Keep the original snapshot
				-- until dispatch or an edit, without reapplying it on return.
				local pending = table.clone(handoff)
				pending.panel = Panel.key(lane.home(), nil)
				lanes.handoff:set_key(chat, pending)
			end)
		end)
		local function unchanged(handoff: any, entries: { Atoms.AtomEntry }): boolean
			return lane.draft:get() == handoff.text
				and Atoms.same(entries, handoff.atoms or {})
				and same(lane.quotes:get(), handoff.quotes or {})
				and same(Shared.cargo_of(chat), handoff.cargo or {})
		end
		local function ready(): boolean
			local model, access = lane.settings.model:get(), lane.settings.access:get()
			return model ~= nil and model ~= "" and access ~= nil
				and (access ~= "auto" or store.offers_auto(model))
				and lane.seed:get() ~= nil and file_notice:get() == nil
		end
		ui.effect(function()
			local handoff = lanes.handoff:get()[chat]
			if not handoff or not handoff.panel then return end
			if not unchanged(handoff, lane.atoms:get()) then
				lanes.handoff:set_key(chat, nil)
			elseif ready() then
				ui.after(0, function()
					if not lanes.handoff:peek()[chat] or not ready() then return end
					lanes.handoff:set_key(chat, nil)
					if unchanged(handoff, Atoms.live(lane.atoms)) then send(handoff.text, true) end
				end)
			end
		end)
	end
	return { open = open, resume = resume, file_notice = file_notice }
end

return M
