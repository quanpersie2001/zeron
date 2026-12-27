ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
require("./settings_stub")
local ModelPicker = require("@ds/model_picker")
local Favorites = require("@account/model_favorites")

local MODELS: { ModelPicker.Model } = {
	{ value = "claude-code/opus", label = "Opus", harness = "claude-code", favorite = false },
	{ value = "claude-code/sonnet", label = "Sonnet", harness = "claude-code", favorite = true },
}

return ui.column {
	w_full = true,
	h_full = true,
	p = "$space.4",
	ui.presence(ui.state("test_bare_picker", false), function(bare: boolean): Node
		return ModelPicker {
			model = ui.state("test_favorite_model", "claude-code/opus" :: string?),
			effort = ui.state("test_favorite_effort", nil :: string?),
			device = ui.state("test_favorite_device", nil :: string?),
			favorite_store = if bare then nil else Favorites,
			harnesses = { { id = "claude-code", label = "Claude", mark = "claude" } },
			models = MODELS,
		}
	end),
}
