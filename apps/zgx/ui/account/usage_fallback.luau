local M = {}

export type Evaluation = {
	kind: string,
	account: any?,
}

local function here_device(): string?
	local sessions = require("@account/sessions")
	for _, d in sessions.devices:get() or {} do
		if d.here then
			return d.id
		end
	end
	return nil
end

function M.account_key(device: string?): string
	if device == nil or device == here_device() then
		return ""
	end
	local cloud = require("@account/cloud")
	if cloud.on_device(device) or device == cloud.device() then
		return "cloud"
	end
	return device
end

function M.accounts_on(all: any, harness: string?, provider: string?): { any }?
	if type(all) ~= "table" or type(harness) ~= "string" or harness == "" then
		return nil
	end
	local rows = all[harness]
	if type(rows) ~= "table" then
		return nil
	end
	if provider == nil or provider == "" then
		return rows
	end
	local out = {}
	for _, account in rows do
		if account.provider == provider then
			table.insert(out, account)
		end
	end
	return out
end

local function window_state(window: any, now: number): string
	if type(window) ~= "table" or type(window.used) ~= "number" then
		return "unknown"
	end
	if window.used >= 1 then
		if type(window.resets) == "number" and window.resets > now then
			return "exhausted"
		end
		return "unknown"
	end
	return "available"
end

function M.account_state(account: any, now: number): string
	if type(account) ~= "table" or account.error ~= nil then
		return "unknown"
	end
	if type(account.fetched) ~= "number" or type(account.windows) ~= "table" or #account.windows == 0 then
		return "unknown"
	end
	local exhausted = false
	local unknown = false
	for _, window in account.windows do
		local state = window_state(window, now)
		if state == "exhausted" then
			exhausted = true
		elseif state == "unknown" then
			unknown = true
		end
	end
	if exhausted then
		return "exhausted"
	end
	if unknown then
		return "unknown"
	end
	return "available"
end

function M.account_pending(account: any): boolean
	return type(account) == "table"
		and account.error == nil
		and (type(account.fetched) ~= "number" or type(account.windows) ~= "table" or #account.windows == 0)
end

function M.pending(rows: { any }?): boolean
	if type(rows) ~= "table" then
		return false
	end
	for _, account in rows do
		if M.account_pending(account) then
			return true
		end
	end
	return false
end

function M.evaluate(rows: { any }?, now: number): Evaluation
	if type(rows) ~= "table" or #rows == 0 then
		return { kind = "unknown" }
	end
	local active = nil
	for _, account in rows do
		if account.active then
			active = account
			break
		end
	end
	if active == nil or M.account_state(active, now) ~= "exhausted" then
		return { kind = "none" }
	end
	local candidate = nil
	local not_all_exhausted = false
	local unknown = false
	for _, account in rows do
		local state = M.account_state(account, now)
		if state == "unknown" then
			unknown = true
		elseif state == "available" then
			not_all_exhausted = true
			if not account.active and account.can_switch and candidate == nil then
				candidate = account
			end
		end
	end
	if candidate ~= nil then
		return { kind = "offer", account = candidate }
	end
	if not_all_exhausted then
		return { kind = "none" }
	end
	if unknown then
		return { kind = "unknown" }
	end
	return { kind = "exhausted" }
end

function M.fallback_value(fallback: any): string?
	if type(fallback) ~= "table" or type(fallback.harness) ~= "string" or type(fallback.model) ~= "string" then
		return nil
	end
	if fallback.harness == "" or fallback.model == "" then
		return nil
	end
	return `{fallback.harness}/{fallback.model}`
end

function M.find_model(models: { any }, harness: string?, model: string?): any?
	local value = M.fallback_value({ harness = harness, model = model })
	if value == nil then
		return nil
	end
	for _, row in models do
		if row.harness == harness and (row.value == value or row.value == model) then
			return row
		end
	end
	return nil
end

function M.row_for_value(models: { any }, value: string?): any?
	if value == nil then
		return nil
	end
	for _, row in models do
		if row.value == value then
			return row
		end
	end
	return nil
end

return M
