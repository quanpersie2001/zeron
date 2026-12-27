local ds = require("@ds")
ds.setup()
local consent = require("@screens/templates/provider_consent")
local answer = ui.state("answer", "")
local item = ui.state("item", {
	provider = "Codex",
	kind = "config_dir",
	value = "~/.zeron/codex",
	requester = { chatId = "chat", title = "Build tools" },
} :: any)
ui.actions {
	["providers.decide"] = function(allow)
		answer:set(tostring(allow))
	end,
}
ui.command { id = "dark", title = "Dark", run = function() ui.theme.follow_system(false); ui.theme.current:set("zeron-dark") end }
ui.command { id = "light", title = "Light", run = function() ui.theme.follow_system(false); ui.theme.current:set("zeron-light") end }

return ui.column {
	w_full = true,
	h_full = true,
	bg = "$background",
	ui.presence(function(): string
		return item:get().kind
	end, function(): Node
		return consent.View(item:peek())
	end, { w_full = true, h_full = true }),
}
