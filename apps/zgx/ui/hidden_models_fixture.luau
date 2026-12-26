local Hidden = require("@account/hidden_models")

local hide = ui.state("hidden_model_fixture_hidden", {} :: { [string]: boolean })
local out = ui.state("hidden_model_fixture_result", "")

local function models(): { any }
	local list = {
		{ value = "claude-code/opus", harness = "claude-code" },
		{ value = "claude-code/sonnet", harness = "claude-code" },
		{ value = "codex/gpt-5.5", harness = "codex" },
	}
	for _, m in list do
		m.hidden = hide:peek()[m.value]
	end
	return list
end

local function values(list: { any }): string
	local parts: { string } = {}
	for _, m in list do
		table.insert(parts, m.value)
	end
	return table.concat(parts, ",")
end

ui.command {
	id = "hidden_models_filter",
	title = "Filter hidden models",
	run = function()
		local list = models()
		local visible = Hidden.visible(list)
		out:set(`{tostring(visible == list)}|{values(visible)}`)
	end,
}
return ui.text { "hidden models", literal = true }
