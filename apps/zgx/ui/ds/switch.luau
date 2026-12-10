export type Props = {
	value: State<boolean>,
	label: Label?,
	disabled: (boolean | () -> boolean)?,
	on_change: ((on: boolean) -> ())?,
}

local motion = require("@self/motion")
local control = require("@self/control")

local W, H, KNOB, INSET = 40, 24, 18, 3

return function(props: Props): Node
	local value = props.value
	local function disabled(): boolean
		return control.value(props.disabled) == true
	end
	local function flip()
		if disabled() then
			return
		end
		value:toggle()
		if props.on_change then
			props.on_change(value:peek())
		end
	end
	return ui.div {
		role = "switch",
		checked = value,
		label = props.label,
		focusable = true,
		disabled = if props.disabled == nil then nil else disabled,
		opacity = if props.disabled == nil
			then nil
			else function()
				return if disabled() then "$zeron.disabled" else 1
			end,
		cursor = function()
			return if disabled() then "default" else "pointer"
		end,
		focus = { outline = 1, outline_offset = 1, outline_color = "$focus.ring" },
		on_click = flip,
		on_key = function(e)
			if e.key == " " or e.key == "Enter" then
				flip()
				return true
			end
			return false
		end,
		w = W,
		h = H,
		shrink = 0,
		relative = true,
		rounded = "$radius.full",
		bg = ui.tween(value, { from = "$zeron.switch.track", to = "$zeron.switch.on", duration = 180 }),
		ui.div {
			id = "switch-knob",
			absolute = true,
			left = INSET,
			top = INSET,
			w = KNOB,
			h = KNOB,
			rounded = "$radius.full",
			bg = "$zeron.switch.knob",
			shadow = "$zeron.switch.knob_lift",
			x = motion.spring(value, { from = 0, to = W - KNOB - INSET * 2, stiffness = 420, damping = 30 }),
		},
	}
end
