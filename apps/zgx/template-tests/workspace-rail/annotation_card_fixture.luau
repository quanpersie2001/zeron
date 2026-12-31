require("@ds").setup()
local Cargo = require("@ds/composer_cargo")
local UserMessage = require("@ds/user_message")

local NOTED = "The passage picked out, long enough to run on past the few lines a card keeps of it. "
local items = ui.state("annotation_items", {
	{ id = "q1", kind = "annotation", name = "Zeron", index = 1, note = "Why this one?", quote = string.rep(NOTED, 8), meta = NOTED },
} :: { any })

return ui.column {
	id = "root",
	w_full = true,
	h_full = true,
	p = 24,
	justify = "between",
	UserMessage {
		id = "m1",
		text = "Look at these",
		attachments = {
			{ kind = "file", name = "[2] Fixture Agent", quote = string.rep(NOTED, 8), comment = "Why this one?" },
			{ kind = "file", name = "[3] Fixture Agent", quote = "A second passage", comment = "And this?" },
			{ kind = "file", name = "[7] Fixture Agent", quote = "One with nothing said of it" },
		},
	},
	Cargo.Strip { items = items, on_remove = function() end },
}
