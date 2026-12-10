local Hidden = require("@account/hidden_models")

local MODELS = {
	{ value = "claude-code/opus", harness = "claude-code" },
	{ value = "claude-code/sonnet", harness = "claude-code" },
	{ value = "codex/gpt-5.5", harness = "codex" },
}
local out = ui.state("hidden_model_probe", "")
local set_out = ui.state("hidden_model_set_probe", "")

local function values(list: { any }): string
	local parts: { string } = {}
	for _, m in list do
		table.insert(parts, m.value)
	end
	return table.concat(parts, ",")
end

ui.command {
	id = "hidden_models_probe",
	title = "Probe hidden model filtering",
	run = function()
		local visible = Hidden.visible(MODELS)
		out:set(`{tostring(visible == MODELS)}|{values(visible)}`)
	end,
}
ui.command {
	id = "hidden_models_set_probe",
	title = "Probe hidden model changes",
	run = function()
		local before = Hidden.hidden:peek()
		Hidden.set("claude-code/opus", true)
		local marked = Hidden.hidden:peek()
		local is = Hidden.is("claude-code/opus")
		Hidden.set("claude-code/opus", false)
		local after = Hidden.hidden:peek()
		set_out:set(`{tostring(marked ~= before)}|{tostring(is)}|{tostring(after ~= marked)}|{tostring(after["claude-code/opus"] == nil)}`)
	end,
}

return ui.text { "hidden models", literal = true }
