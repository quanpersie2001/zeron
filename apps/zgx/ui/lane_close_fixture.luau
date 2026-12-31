local fixture = require("./lanes_fixture")
local lanes = require("@app/screens/chat/lanes") :: any
local sessions = require("@account/sessions") :: any

local watches = ui.state("test_close_watches", {} :: { any })
local reply_watches = ui.state("test_close_reply_watches", {} :: { any })
local pending = nil :: any
local delayed_id = ""
local watch = lanes.watch
lanes.watch = function(slot: string, id: string?, ...: any)
	local rows = table.clone(watches:peek())
	table.insert(rows, { slot = slot, id = id or "none" })
	watches:set(rows)
	return watch(slot, id, ...)
end
local create = sessions.create_from_history
ui.command { id = "delay_create_reply", title = "Delay the submitted side creation", run = function()
	sessions.create_from_history = function(req: any): any
		delayed_id = req.id
		return { after = function(_self: any, done: any, failed: any)
			pending = function() create(req):after(done, failed) end
		end }
	end
end }
ui.command { id = "release_create_reply", title = "Resolve the submitted side creation", run = function()
	local reply = pending
	pending = nil
	if reply then reply() end
	reply_watches:set(table.clone(watches:peek()))
end }
ui.command { id = "reopen_submitted_side", title = "Reopen the submitted chat in a new tab", run = function()
	lanes.open("chat-1", { kind = "side_chat", id = delayed_id, title = "Submitted side" })
end }
return fixture
