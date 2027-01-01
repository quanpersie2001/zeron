local ds = require("@ds")
local Onboarding = ds.Onboarding

local M = {}

local TITLE = ui.t("onboarding.signin.title")
local LINES = {
	ui.t("onboarding.signin.lines.phone"),
	ui.t("onboarding.signin.lines.machines"),
}

local WORD, MEASURE = 184, 300

export type Props = {
	status: State<string>?,
	on_create: (() -> ())?,
	on_existing: (() -> ())?,
	on_cancel: (() -> ())?,
	on_skip: (() -> ())?,
	says: (() -> string?)?,
}

function M.screen(props: Props?): Node
	local p: Props = props or {}
	local status = p.status or ui.state("signin_status", "ready")
	local function said(): string
		local s = status:get()
		if s == "waiting" then
			return ui.t("onboarding.signin.waiting"):get()
		elseif s == "failed" then
			return (if p.says then p.says() else nil) or ui.t("onboarding.signin.failed"):get()
		end
		return ""
	end
	local lines: { Node } = {}
	for _, l in LINES do
		table.insert(lines, ui.text { l, text_size = "$font.size.lg", line_height = "$font.line.lg", color = "$text.secondary", wrap = true })
	end
	local gap = ui.theme.get("space.5") :: number
	local line_h = ui.theme.get("font.line.md") :: number
	local words = ui.column {
		id = "copy",
		relative = true,
		grow = 1,
		min_w = WORD,
		max_w = MEASURE,
		ml = "$space.4",
		gap = "$space.5",
		ds.Text { TITLE, style = "display", heading = 1, wrap = true },
		ui.column { w_full = true, gap = "$space.2", table.unpack(lines) },
		ui.text {
			said,
			absolute = true,
			left = 0,
			bottom = -(gap + line_h),
			h = line_h,
			text_size = "$font.size.md",
			line_height = "$font.line.md",
			color = function()
				return if status:get() == "failed" then "$zeron.tone.danger.ink" else "$text.secondary"
			end,
		},
	}
	local inset = ui.theme.get("space.6") :: number
	local pad = ui.theme.get("space.4") :: number
	local room = ui.ref()
	local function row_w(): number
		return math.max(WORD, math.min(MEASURE + pad, room.width or 680 - 2 * inset))
	end
	return Onboarding.Step {
		center = true,
		lead = Onboarding.Quiet {
			label = function()
				return if status:get() == "waiting" then ui.t("common.cancel"):get() else ui.t("onboarding.signin.have_account"):get()
			end,
			on_click = function()
				local go = if status:peek() == "waiting" then p.on_cancel else p.on_existing
				if go then
					go()
				end
			end,
		},
		aside = Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = p.on_skip },
		continue = {
			label = function()
				local s = status:get()
				return if s == "waiting"
					then ui.t("onboarding.signin.waiting_browser"):get()
					elseif s == "failed" then ui.t("onboarding.try_again"):get()
					else ui.t("onboarding.signin.create"):get()
			end,
			disabled = function()
				return status:get() == "waiting"
			end,
			on_click = p.on_create,
		},
		ui.column {
			ref = room,
			w_full = true,
			grow = 1,
			min_h = 0,
			items = "center",
			justify = "center",
			pointer_events = "none",
			ui.row {
				id = "words",
				w = row_w,
				items = "center",
				words,
			},
		},
	}
end

return M
