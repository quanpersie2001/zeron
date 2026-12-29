ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
require("./files_stub")
local T = require("@ds/transcript")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local branching = require("@app/screens/chat/branching")
local toast = require("@ds/toast")

local session = ui.state("branch_session", { id = "source", device = "mac" } :: any)
local messages = ui.state("branch_messages", {
	{ id = "origin", role = "origin", text = "", from = "Original chat" },
	{ id = "u", role = "user", text = "The original request", omitted = 3 },
	{ id = "a", role = "assistant", text = "The finished answer", copy = "The finished answer", branches = true },
} :: { any })
sessions.now:set({ state = "ready", devices = { { id = "mac", name = "Mac", platform = "macos", here = true, history = true, online = true } }, projects = {}, chats = {}, archived = {}, places = { pinned = {}, sections = {} }, places_ready = true } :: any)
local sends = ui.state("branch_sends", 0)
local stub_store = require("@app/screens/chat/store") :: any
stub_store.send = function(_: any): any sends:set(sends:peek() + 1); return nil end
local calls = ui.state("branch_calls", {} :: { any })
local opened = ui.state("branch_opened", "source")
local error_type = ui.state("branch_error_type", "")
local held = ui.state("branch_hold", false)
local done: (() -> ())? = nil
local failed: ((any) -> ())? = nil
local notice = ui.state("branch_notice", nil :: any)
local stub_sessions = sessions :: any
stub_sessions.create_from_history = function(req: any): any
	local all = table.clone(calls:peek())
	table.insert(all, req)
	calls:set(all)
	return { after = function(_: any, ok: () -> (), bad: (any) -> ())
		if held:peek() then done, failed = ok, bad
		else ok() end
	end }
end
local stub_route = route :: any
stub_route.open_session = function(id: string) opened:set(id) end
local stub_toast = toast :: any
stub_toast.show = function(t: any): number notice:set(t); return 0 end
local function current(): any? return session:get() end
local offered = ui.state("branch_offered", true)
ui.effect(function() offered:set(branching.offered(current)) end)
ui.command { id = "old", title = "Old host", run = function()
	local now = table.clone(sessions.now:peek())
	now.devices = { { id = "mac", name = "Mac", platform = "macos", here = true, history = false, online = true } }
	sessions.now:set(now)
end }
ui.command { id = "offline", title = "Offline host", run = function()
	local now = table.clone(sessions.now:peek())
	now.devices = { { id = "mac", name = "Mac", platform = "macos", here = true, history = true, online = false } }
	sessions.now:set(now)
end }
ui.command { id = "cloud", title = "Cloud host", run = function()
	local now = table.clone(sessions.now:peek())
	now.devices = { { id = "mac", name = "Cloud", platform = "cloud", here = false, cloud = true } }
	sessions.now:set(now)
end }
ui.command { id = "cloud_id", title = "Cloud id without a device row", run = function()
	session:set({ id = "source", device = "cloud-a" })
end }
ui.command { id = "normal", title = "Switch to an ordinary chat", run = function()
	session:set({ id = "ordinary", device = "mac" })
	local now = table.clone(sessions.now:peek())
	now.devices = { { id = "mac", name = "Mac", platform = "macos", here = true, history = true, online = true } }
	sessions.now:set(now)
end }
ui.command { id = "unmarked", title = "An answer without the turn marker", run = function()
	messages:set({ { id = "a", role = "assistant", text = "The finished answer", copy = "The finished answer" } })
end }
ui.command { id = "streaming", title = "An unfinished answer", run = function()
	messages:set({ { id = "a", role = "assistant", text = "The finished answer", copy = "The finished answer", branches = true, streaming = true } })
end }
ui.command { id = "long", title = "More messages arrive below the menu", run = function()
	local all = table.clone(messages:peek())
	for i = 1, 40 do table.insert(all, { id = `later-{i}`, role = "user", text = `Later message {i}` }) end
	messages:set(all)
end }
ui.command { id = "remove", title = "The menu's message disappears", run = function() messages:set({}) end }
ui.command { id = "host_error", title = "Use a rejected host promise", run = function()
	stub_sessions.create_from_history = function(_: any): any
		local promise = ui.call("test.reject_history")
		promise:after(function() end, function(err: any) error_type:set(type(err)) end)
		return promise
	end
end }
ui.command { id = "hold", title = "Hold branch creation", run = function() held:set(true) end }
ui.command { id = "branch_twice", title = "Repeat the same request", run = function()
	branching.branch("source", "a")
	branching.branch("source", "a")
end }
ui.command { id = "resolve", title = "Finish held creation", run = function() if done then done() end end }
ui.command { id = "reject", title = "Reject held creation", run = function() if failed then failed({ message = "Engine refused" }) end end }
return ui.column {
	w_full = true, h_full = true,
	ui.button { id = "elsewhere", label = "Elsewhere", "Elsewhere" },
	T.Transcript {
		messages = messages,
		on_branch = function(m: any)
			if branching.offered(current) then branching.branch(current().id, m.id) end
		end,
		branch_offered = function(): boolean return branching.offered(current) end,
		branch_locked = function(): string? return branching.locked(current) end,
	},
}
