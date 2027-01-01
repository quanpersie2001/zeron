export type Step = "signin" | "appearance" | "providers" | "done"
export type Path = "signed_in" | "skipped"
export type Appearance = "system" | "dark" | "light"
export type Account = "create" | "existing"
export type SignIn = "ready" | "waiting" | "failed"

local M = {}

M.PATHS = {
	signed_in = { "signin", "appearance", "providers", "done" },
	skipped = { "signin", "appearance", "providers", "done" },
} :: { [Path]: { Step } }

export type Scope = "account" | "device"
M.PAGES = {
	appearance = "device",
	providers = "device",
} :: { [string]: Scope }
M.NEWS = {} :: { string }

M.device_done = ui.persist("onboarding_done", {} :: { [string]: boolean })
M.passed = ui.state("passed", {} :: { [string]: boolean })
M.replay = ui.shared("onboarding.replay", false):peek() == true

local start = ui.shared("onboarding.start", "signin"):peek() :: Step
M.step = ui.state("step", start)
M.path = ui.state("path", "skipped" :: Path)

local visits = require("@app/screens/visits").new("onboarding", function(): string?
	return M.step:get()
end)
M.visit = visits.visit
M.once_a_visit = visits.once
M.ask_until_answered = visits.ask_until_answered
M.answered = visits.answered
M.answer = visits.answer
M.account = ui.state("account", "create" :: Account)
M.signin = ui.state("signin", "ready" :: SignIn)
M.appearance = ui.persist("appearance", "system" :: Appearance)
M.last_org = ui.persist("last_org", "")

local function way(): { Step }
	return M.PATHS[M.path:get()]
end

function M.order(): { Step }
	return way()
end

function M.position(step: Step): (number?, number)
	local n: number? = nil
	local count = 0
	for _, s in way() do
		if s ~= "signin" then
			count += 1
			if s == step then
				n = count
			end
		end
	end
	return n, count
end

return M
