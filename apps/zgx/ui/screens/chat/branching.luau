--!strict

local sessions = require("@account/sessions")
local lanes = require("@app/screens/chat/lanes")
local route = require("@app/screens/shell/route")
local toast = require("@ds/toast")

local M = {}
local creating: { [string]: boolean } = {}
local ids: { [string]: string } = {}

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
	if d and d.online == false then return ui.t("chat.branch.offline"):get() end
	return nil
end

function M.branch(source: string, through: string)
	local key = `{source}\0{through}`
	if creating[key] then return end
	creating[key] = true
	local id = ids[key] or lanes.new_id()
	ids[key] = id
	sessions.create_from_history { id = id, source = source, mode = "branch", through = through }:after(function()
		creating[key], ids[key] = nil, nil
		route.open_session(id)
	end, function(err: any)
		creating[key] = nil
		local message = if type(err) == "table" or type(err) == "userdata" then err.message else if type(err) == "string" then err else nil
		toast.show {
			title = ui.t("chat.branch.failed"):get(),
			body = if message == "old_host" then ui.t("chat.branch.old_host"):get() else message,
			tone = "danger",
		}
	end)
end

return M
