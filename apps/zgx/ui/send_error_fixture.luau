local ds = require("@ds")
ds.setup()
local Transcript = require("@ds/transcript").Transcript
local messages = ui.state("test_send_error_messages", {})
local retried = ui.state("test_send_error_retry", "")

local View = ui.component(function()
	return ui.column {
		w_full = true,
		h_full = true,
		Transcript {
			messages = messages,
			on_retry = function(id: string)
				retried:set(id)
			end,
		},
	}
end)
return View {}
