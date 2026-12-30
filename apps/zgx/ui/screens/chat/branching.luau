--!strict

local sessions = require("@account/sessions")
local lanes = require("@app/screens/chat/lanes")
local route = require("@app/screens/shell/route")
local toast = require("@ds/toast")

local M = {}
local creating: { [string]: boolean } = {}
local ids: { [string]: string } = {}
local opening: string? = nil
local from = route.current:peek()

-- Panel chats branch from within the parent's route. Leaving that route
-- cancels automatic navigation even if the user comes back before the reply.
ui.effect(function()
	local now = route.current:get()
	if now.name ~= from.name or now.session ~= from.session then opening = nil end
end)

local function device(session: () -> (any?)): sessions.Device?
	local s = session()
	if s then
		for _, d in sessions.devices:get() do
			if d.id == s.device then return d end
		end
	end
	return nil
end

function M.offered(session: () -> (any?)): boolean
	local s = session()
	local d = device(session)
	return not ((d and d.cloud == true) or (s and type(s.device) == "string" and string.sub(s.device, 1, 6) == "cloud-"))
end

function M.locked(session: () -> (any?)): string?
	local d = device(session)
	if d and d.history == false then return ui.t("chat.branch.old_host"):get() end
	if not d or d.online == false then return ui.t("chat.branch.offline"):get() end
	return nil
end

function M.branch(source: string, through: string)
	local key = `{source}\0{through}`
	if creating[key] then return end
	creating[key] = true
	local id = ids[key] or lanes.new_id()
	ids[key] = id
	opening, from = id, route.current:peek()
	sessions.create_from_history { id = id, source = source, mode = "branch", through = through }:after(function()
		creating[key], ids[key] = nil, nil
		if opening ~= id then return end
		opening = nil
		route.open_session(id)
	end, function(err: any)
		creating[key] = nil
		if opening == id then opening = nil end
		local message = if type(err) == "table" or type(err) == "userdata" then err.message else if type(err) == "string" then err else nil
		-- A destination conflict is definitive. Timeouts and lost replies may
		-- already have created this id, so retain it for those retries.
		if message == "history_conflict" then ids[key] = nil end
		toast.show {
			title = ui.t("chat.branch.failed"):get(),
			body = if message == "old_host" then ui.t("chat.branch.old_host"):get()
				elseif message == "history_conflict" then require("@app/screens/chat/history_error").message(err, "chat.branch.failed") else message,
			tone = "danger",
		}
	end)
end

return M
