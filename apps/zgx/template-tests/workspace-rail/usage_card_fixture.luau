require("@ds").setup()
local agents = require("@account/agents") :: any
for _, name in { "watch_device", "refresh_device", "load" } do
	agents[name] = function() end
end
agents.now:set({ state = "ready", list = { { id = "claude-code", name = "Claude Code", enabled = true } } })
agents.on_device:set({ [""] = { ["claude-code"] = { {
	active = true,
	plan = "Max",
	windows = { { label = "Session", used = 0.1, resets = 2000000000 }, { label = "Week", used = 0.2 } },
} } } })
return ui.column { pt = 300, require("@app/screens/shell/workspace_account")(32) }
