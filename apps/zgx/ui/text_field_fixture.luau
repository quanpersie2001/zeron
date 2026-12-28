ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()

local code = ui.state("text_field_code", "typed")
local notes = ui.state("text_field_notes", "notes")
local other = ui.state("text_field_other", "")
local events = ui.state("text_field_events", "")
local demo = ui.state("text_field_demo", "")
local function note(text: string)
	local had = events:peek()
	events:set(if had == "" then text else `{had}|{text}`)
end

return ui.column {
	w_full = true,
	h_full = true,
	p = "$space.4",
	gap = "$space.4",
	bg = "$background",
	ui.presence(demo, function(name: string): Node
		if name == "text_field" then
			return ui.scroll { w_full = true, h_full = true, require("@demos/text_field").demo() }
		elseif name == "text_area" then
			return ui.scroll { w_full = true, h_full = true, require("@demos/text_area").demo() }
		end
		return ui.div {}
	end),
	ds.TextField {
		value = code,
		name = "Code path",
		mono = true,
		clearable = true,
		on_blur = function()
			note(`blur:{code:peek()}`)
		end,
		on_clear = function()
			note("clear")
		end,
	},
	ds.TextArea {
		value = notes,
		name = "Notes",
		on_blur = function()
			note(`area blur:{notes:peek()}`)
		end,
	},
	ds.TextField { value = other, name = "Other" },
}
