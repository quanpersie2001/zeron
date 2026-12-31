local fixture = require("./lanes_fixture")
local store = require("@app/screens/chat/store") :: any
local lanes = require("@app/screens/chat/lanes") :: any
local shared = require("@app/screens/chat/shared")
local Atoms = require("@ds/composer_atoms")
local SideHandoff = require("@app/screens/chat/side_handoff")
local Commands = require("@app/screens/chat/zeron_commands")

local slice = ui.state("test_side_slice", nil :: any)
ui.command { id = "slice_question_atoms", title = "Slice a side question's atoms", run = function()
	local input = slice:peek()
	local _, arg = Commands.of_text(input.raw, Commands.rows({ side = true }, true, true))
	slice:set(SideHandoff.question_atoms(input.raw, arg :: string, input.atoms))
end }

local bound: { [string]: string } = {}
local watch = lanes.watch
lanes.watch = function(slot: string, id: string?, ...: any)
	if id then bound[id] = slot end
	return watch(slot, id, ...)
end
local request = ui.state("test_side_request", nil :: any)
local request_bound = ui.state("test_side_request_bound", false)
local send = store.send
store.send = function(req: any): any
	request:set(table.clone(req))
	request_bound:set(bound[req.session] ~= nil)
	return send(req)
end

ui.command { id = "edit_after_rejection", title = "Edit immediately after a refused side command", run = function()
	local new_side_chat = lanes.new_side_chat
	lanes.new_side_chat = function(...: any): string?
		local id = new_side_chat(...)
		if not id then
			ui.after(0, function()
				Atoms.apply(shared.text, shared.atoms, "new token", {
					{ id = "new", from = 4, to = 9, data = { kind = "chat", label = "token", link = "new-link" } },
				})
			end)
		end
		return id
	end
end }

ui.command { id = "reassign_created_child", title = "Create assigns another device before dispatch", run = function()
	local sessions = require("@account/sessions") :: any
	local create = sessions.create_from_history
	sessions.create_from_history = function(req: any): any
		local result = create(req)
		return { after = function(_self: any, done: (any) -> (), failed: any)
			result:after(function(value: any)
				local now = table.clone(sessions.now:peek())
				now.children = table.clone(now.children)
				for owner, list in now.children do
					local updated = table.clone(list)
					for i, row in updated do
						if row.id == req.id then
							local child = table.clone(row)
							child.device = "box"
							updated[i] = child
						end
					end
					now.children[owner] = updated
				end
				sessions.now:set(now)
				done(value)
			end, failed)
		end }
	end
end }

ui.command { id = "change_access_during_create", title = "The source becomes supervised while creating", run = function()
	local sessions = require("@account/sessions") :: any
	local create = sessions.create_from_history
	sessions.create_from_history = function(req: any): any
		local result = create(req)
		return { after = function(_self: any, done: (any) -> (), failed: any)
			result:after(function(value: any)
				store.session:set_key("access", "supervised")
				done(value)
			end, failed)
		end }
	end
end }

return fixture
