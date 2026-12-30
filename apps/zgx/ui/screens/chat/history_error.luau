--!strict

local locale = require("@ds/locale")
local M = {}

local keys: { [string]: string } = {
	too_large = "chat.lane_tab.file_too_large",
	offline = "chat.branch.offline",
	old_host = "chat.history_errors.old_host",
	missing = "chat.lanes.need_conversation",
	history_conflict = "chat.history_errors.conflict",
	history_syncing = "chat.history_errors.syncing",
	history_host_syncing = "chat.history_errors.host_syncing",
	history_source_unknown = "chat.history_errors.source_unknown",
}

-- Older local hosts returned these sentences instead of stable codes.
local legacy: { [string]: string } = {
	["This chat was already started elsewhere. Open a new chat to change its destination."] = "history_conflict",
	["The chat hasn't synced to this computer yet. Try again."] = "history_syncing",
	["The new folder hasn't synced to the host yet. Try again."] = "history_host_syncing",
	["The source chat’s computer is not known yet. Try again once it has loaded."] = "history_source_unknown",
	["Start a conversation before creating a side chat."] = "missing",
}

function M.message(err: any, fallback: string): string
	local word = if type(err) == "table" or type(err) == "userdata" then err.message elseif type(err) == "string" then err else nil
	local key = if type(word) == "string" then keys[legacy[word] or word] else nil
	-- Unknown status codes need a fallback; an engine's explanation should
	-- still say why the operation failed, as the branch dialog does.
	if not key and type(word) == "string" and string.find(word, "%s") and not string.match(word, "^RPC error ") then return word end
	if not key and type(err) == "table" and err.phase == "create" then key = "chat.lanes.couldnt_create" end
	return locale.s(key or fallback)
end

return M
