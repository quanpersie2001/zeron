local M = {}

export type Evaluation = {
	kind: "none" | "unknown" | "offer" | "exhausted",
	account: any?,
	pending: boolean?,
}

function M.accounts_on(all: any, harness: string, provider: string?): { any }?
	local rows = all[harness]
	if not rows or not provider or provider == "" then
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

-- One live limit is enough to exhaust an account. An expired limit doesn't
-- tell us whether the account is available again; wait for fresh usage.
local function state(account: any, now: number): string
	if account.error ~= nil then
		return "unknown"
	end
	if type(account.fetched) ~= "number" or type(account.windows) ~= "table" or #account.windows == 0 then
		return "pending"
	end
	local result = "available"
	for _, window in account.windows do
		if type(window.used) ~= "number" then
			result = "unknown"
		elseif window.used >= 1 then
			if type(window.resets) == "number" and window.resets > now then
				return "exhausted"
			end
			result = "unknown"
		end
	end
	return result
end

function M.evaluate(rows: { any }?, now: number): Evaluation
	if not rows or #rows == 0 then
		return { kind = "unknown" }
	end
	local active, candidate = nil, nil
	local available, unknown, pending = false, false, false
	for _, account in rows do
		local status = state(account, now)
		if account.active and not active then
			active = status
		end
		if status == "available" then
			available = true
			if not account.active and account.can_switch then
				candidate = candidate or account
			end
		elseif status == "pending" then
			pending = true
		elseif status == "unknown" then
			unknown = true
		end
	end
	if active ~= "exhausted" then
		return { kind = "none", pending = active == "pending" }
	elseif candidate then
		return { kind = "offer", account = candidate }
	elseif available then
		return { kind = "none" }
	elseif unknown or pending then
		return { kind = "unknown", pending = pending }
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

return M
