-- Selection questions reuse this owner's most recently visited side chat.
local lanes = require("@app/screens/chat/lanes")
local Shared = require("@app/screens/chat/shared")
local panel = require("@app/screens/panel/state")
local sessions = require("@account/sessions")
local kids = require("@app/screens/shell/kids")

local M = {}

function M.focus(id: string): State<number>
	return ui.state(`chat_quote_focus_{id}`, 0)
end

-- Consume only once an actual composer exists, including unsent side chats.
function M.bind_focus(id: string, focus: State<number>)
	local request = M.focus(id)
	local mounted = false
	local function take()
		if mounted and request:peek() > 0 then
			request:set(0)
			focus:add(1)
		end
	end
	ui.on_mount(function()
		mounted = true
		take()
	end)
	ui.on_cleanup(function() mounted = false end)
	ui.effect(function()
		if request:get() > 0 then ui.after(0, take) end
	end)
end

function M.target(state: any, source: string, owner: string?): any
	local home = lanes.side_owner(owner or source)
	local function belongs(id: string): boolean
		if lanes.unsent:get()[id] == home then return true end
		for _, row in sessions.children(home) do
			if row.id == id and row.parent == home and not kids.is_child_thread(row) then return true end
		end
		return false
	end
	local function side(id: string?): any
		for _, tab in state.tabs do
			if tab.id == id and tab.kind == "side_chat" and tab.chat and tab.chat ~= source and belongs(tab.chat) then
				return tab
			end
		end
		return nil
	end
	local active = side(state.active)
	if active then return active end
	for _, id in state.visited do
		local tab = side(id)
		if tab then return tab end
	end
	for i = #state.tabs, 1, -1 do
		local tab = side(state.tabs[i].id)
		if tab then return tab end
	end
	return nil
end

function M.ask(source: string, owner: string?, quote: any): string?
	if not lanes.takes_side(source) then return nil end
	local home = owner or source
	local tab = M.target(panel.of(panel.key(home, nil)), source, home)
	local id: string?
	if tab then
		id = tab.chat
		-- The opener also reveals a hidden panel, including a previously promoted tab.
		lanes.open(home, { kind = "side_chat", id = tab.chat, title = tab.title or "Side chat", data = tab.data })
	else
		id = lanes.new_side_chat(home, nil, { source = lanes.side_source(source) })
	end
	if id then
		-- Keyed cargo also belongs to a tab before its first send.
		Shared.attach_quote(quote, id)
		M.focus(id):add(1)
	end
	return id
end

return M
