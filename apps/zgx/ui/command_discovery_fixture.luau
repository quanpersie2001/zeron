local ds = require("@ds")
ds.setup()
local Completions = require("@app/screens/chat/completions")
local Invocations = require("@app/screens/chat/invocations") :: any

local text = ui.state("discovery_text", "")
local harness = ui.state("discovery_harness", "codex" :: string?)
local target = ui.state("discovery_target", { chat = "chat-1", device = "d" } :: any)
local takes_side = ui.state("discovery_side", true)
local in_chat = ui.state("discovery_in_chat", true)
local reads = ui.state("discovery_reads", 0)
local result = ui.state("discovery_result", {} :: any)
Invocations.read = function(): any
	reads:add(1)
	return { after = function() end }
end
local completions = Completions.bind {
	key = "discovery",
	text = text,
	agent = function() return harness:get() end,
	target = function() return target:get() end,
	files = function() return nil end,
	in_chat = function() return in_chat:get() end,
	takes_side = function() return takes_side:get() end,
	run = function() end,
}
ui.command { id = "parse", title = "Resolve the draft command", run = function()
	local command, arg, pending = completions.command_of(text:peek())
	result:set({ command = command or "", arg = arg or "", pending = pending == true })
end }
return ui.div {}
