local errors = require("../screens/chat/history_error")
local locale = require("@ds/locale")

local cases = {
	too_large = "chat.lane_tab.file_too_large",
	offline = "chat.branch.offline",
	old_host = "chat.history_errors.old_host",
	missing = "chat.lanes.need_conversation",
	history_conflict = "chat.history_errors.conflict",
	history_syncing = "chat.history_errors.syncing",
	history_host_syncing = "chat.history_errors.host_syncing",
	history_source_unknown = "chat.history_errors.source_unknown",
}

test("history errors: host codes use shared localized messages", function()
	for code, key in cases do
		expect(errors.message({ message = code }, "chat.lanes.couldnt_create")).to_be(locale.s(key))
		expect(errors.message(code, "chat.lanes.couldnt_create")).to_be(locale.s(key))
	end
end)

test("history errors: legacy sentences use the same localized messages", function()
	for sentence, code in {
		["This chat was already started elsewhere. Open a new chat to change its destination."] = "history_conflict",
		["The chat hasn't synced to this computer yet. Try again."] = "history_syncing",
		["The new folder hasn't synced to the host yet. Try again."] = "history_host_syncing",
		["The source chat’s computer is not known yet. Try again once it has loaded."] = "history_source_unknown",
		["Start a conversation before creating a side chat."] = "missing",
	} do
		expect(errors.message({ message = sentence }, "chat.lanes.couldnt_create")).to_be(locale.s(cases[code]))
	end
end)

test("history errors: unknown payloads use the caller's translated fallback", function()
	for _, err in { "RPC error -32001: failed", { message = "unknown" }, {}, false, 42 } do
		expect(errors.message(err, "chat.lanes.couldnt_create")).to_be(locale.s("chat.lanes.couldnt_create"))
	end
	expect(errors.message(nil, "chat.branch.failed")).to_be(locale.s("chat.branch.failed"))
end)

test("history errors: creation failures keep their phase while known host codes keep their explanation", function()
	for _, err in { { message = "nope", phase = "create" }, { phase = "create" } } do
		expect(errors.message(err, "chat.lane_tab.didnt_send")).to_be(locale.s("chat.lanes.couldnt_create"))
	end
	expect(errors.message({ message = "nope" }, "chat.lane_tab.didnt_send")).to_be(locale.s("chat.lane_tab.didnt_send"))
	expect(errors.message({ message = "history_syncing", phase = "create" }, "chat.lane_tab.didnt_send")).to_be(locale.s("chat.history_errors.syncing"))
	expect(errors.message({ message = "Cannot read the checkpoint", phase = "create" }, "chat.lane_tab.didnt_send")).to_be("Cannot read the checkpoint")
end)
