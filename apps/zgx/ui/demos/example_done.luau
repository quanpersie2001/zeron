local ds = require("@ds")
local kit = require("@demos/example_kit")

return {
	id = "ex_done",
	title = "All set",
	about = "The last step of setup confirms that your devices are connected.",
	demo = function()
		return kit.stage {
			w = 680,
			h = 500,
			kit.step {
				step = 3,
				count = 3,
				continue = { label = "Open Zeron" },
				kit.form {
					wide = true,
					title = "You’re all set",
					body = "Here’s what was set up.",
					ds.Settings.Group {
						ds.Settings.Row {
							label = "Chats stay in step",
							description = "Your chats and agents sync across all your devices.",
							lead = ui.row {
								w = 32,
								h = 32,
								shrink = 0,
								items = "center",
								justify = "center",
								rounded = "$radius.full",
								bg = "$zeron.tone.success.wash",
								color = "$zeron.tone.success.ink",
								ds.Icon { name = "check-circle", size = 16 },
							},
						},
					},
				},
			},
		}
	end,
}
