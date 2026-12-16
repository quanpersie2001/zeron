local Hidden = require("@account/hidden_models")

local hide = ui.state("hidden_model_probe_hidden", {} :: { [string]: boolean })
local out = ui.state("hidden_model_probe", "")
local move_out = ui.state("hidden_model_move_probe", "")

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
	id = "hidden_models_probe",
	title = "Probe hidden model filtering",
	run = function()
		local list = models()
		local visible = Hidden.visible(list)
		out:set(`{tostring(visible == list)}|{values(visible)}`)
	end,
}
ui.command {
	id = "hidden_models_move_probe",
	title = "Probe which hidden models move to the engine",
	run = function()
		local list = {
			{ value = "claude-code/opus", harness = "claude-code" },
			{ value = "claude-code/sonnet", harness = "claude-code", default = true },
			{ value = "claude-code/mine", harness = "claude-code", custom = true },
			{ value = "pi/moonshot/kimi", harness = "pi" },
			{ value = "pi/zai/glm", harness = "pi", user_default = true },
			{ value = "pi/zai/air", harness = "pi" },
			{ value = "grok/a", harness = "grok", default = true, hidden = true },
			{ value = "grok/b", harness = "grok" },
		}
		local legacy = {
			["claude-code/opus"] = true,
			["claude-code/sonnet"] = true,
			["claude-code/gone"] = true,
			["pi/moonshot/kimi"] = true,
			["pi/zai/glm"] = true,
			["pi/zai/air"] = true,
			["grok/b"] = true,
		}
		local parts: { string } = {}
		for _, harness in { "claude-code", "pi", "codex", "grok" } do
			local keys, add = Hidden.to_move(harness, list, legacy)
			table.sort(keys)
			table.insert(parts, `{harness}:{#keys}:{table.concat(add, ",")}`)
		end
		move_out:set(table.concat(parts, "|"))
	end,
}

return ui.text { "hidden models", literal = true }
