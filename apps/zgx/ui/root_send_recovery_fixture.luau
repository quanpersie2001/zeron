-- Exercise each shipped composer with the pending-row ownership in chat.rs.
ui.override { module = "@app/screens/chat/model_switch", with = "./templates/workspace-rail/screens/chat/model_switch" }
local chat = require("@app/screens/chat")
local composers = {
	root = chat.Composer,
	v2 = require("./templates/zeron-v2/screens/chat/composer"),
	rail = function(): Node
		return require("./templates/workspace-rail/screens/chat/composer")()
	end,
}
local layout = ui.state("root_recovery_layout", "root")
chat.Composer = ui.component(function(): Node
	return composers[layout:get()]()
end)
local fixture = require("./chat_fixture")
local store = require("@app/screens/chat/store") :: any
local shared = require("@app/screens/chat/shared")
local Atoms = require("@ds/composer_atoms")
local request: any = nil
local original = ui.state("root_recovery_request", nil :: any)
local reject: any = nil
local retries = ui.state("root_recovery_retries", 0)
local sessions = require("@account/sessions") :: any
local creation = ui.state("root_recovery_creation", false)
local create_failed: any = nil
local saved_create = sessions.create
sessions.create = function(req: any): any
	if not creation:peek() then return saved_create(req) end
	return { after = function(_: any, _ok: any, err: any) create_failed = err end }
end
ui.command { id = "root_recovery_create_fail", title = "Refuse chat creation", run = function()
	create_failed({ message = "offline" })
end }
local saved_send = store.send
store.send = function(req: any): any
	if not req.fresh then return saved_send(req) end
	request = table.clone(req)
	original:set(request)
	store.messages:set { {
		id = req.message_id, role = "user", text = req.text,
		attachments = { { path = "/tmp/original.txt", name = "original.txt" } }, waiting = "sending",
	} }
	return { after = function(_: any, _ok: any, err: any) reject = err end }
end
store.retry = function(id: string, message: string)
	assert(id == request.session and message == request.message_id)
	retries:add(1)
	store.messages:set { {
		id = request.message_id, role = "user", text = request.text,
		attachments = { { path = "/tmp/original.txt", name = "original.txt" } },
	} }
end
ui.command { id = "root_recovery_file", title = "Carry the original file", run = function()
	shared.push_cargo(nil, { id = "original", path = "/tmp/original.txt", name = "original.txt", kind = "file" })
end }
ui.command { id = "root_recovery_newer", title = "Write a newer draft while sending", run = function()
	Atoms.apply(shared.text, shared.atoms, "Keep my newer draft", {})
	shared.push_cargo(nil, { id = "newer", path = "/tmp/newer.txt", name = "newer.txt", kind = "file" })
end }
ui.command { id = "root_recovery_fail", title = "Refuse the host access acknowledgement", run = function()
	store.messages:set { {
		id = request.message_id, role = "user", text = request.text,
		attachments = { { path = "/tmp/original.txt", name = "original.txt" } }, waiting = "failed",
	} }
	reject({ message = "offline" })
end }
ui.command { id = "root_recovery_read", title = "Read ownership after recovery", run = function()
	ui.state("root_recovery_cargo", {}):set(shared.cargo:peek())
	ui.state("root_recovery_rows", {}):set(store.messages:peek())
end }
return fixture
