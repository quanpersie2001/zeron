local kit = require("@demos/example_kit")
local signin = require("@screens/onboarding/signin")

local shown = ui.state("ex_si_state", "ready")
local WIN_W, WIN_H = 680, 500

local STATES = {
	{ value = "ready", label = "Ready" },
	{ value = "waiting", label = "Waiting" },
	{ value = "failed", label = "Failed" },
}

return {
	id = "ex_signin",
	title = "Sign in",
	about = "Sign in to connect your devices.",
	demo = function()
		return kit.stage {
			states = STATES,
			state = shown,
			w = WIN_W,
			h = WIN_H,
			signin.screen {
				status = shown,
				on_create = function()
					shown:set(if shown:peek() == "ready" then "waiting" else "ready")
				end,
			},
		}
	end,
}
