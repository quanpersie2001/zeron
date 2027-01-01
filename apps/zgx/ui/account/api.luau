local M = {}

export type Org = { id: string, organization_id: string, name: string, role: string? }

function M.orgs(): any
	return ui.call("account.orgs")
end

function M.choose_org(organization_id: string): any
	return ui.call("account.choose_org", organization_id)
end

function M.onboarding(): any
	return ui.call("account.onboarding")
end

function M.onboarded(ids: { string }): any
	return ui.call("account.onboarded", ids)
end

local SAYS: { [string]: string } = {
	offline = "account.api.says.offline",
	signed_out = "account.api.says.signed_out",
	invalid = "account.api.says.invalid",
	not_ready = "account.api.says.not_ready",
	rate_limited = "account.api.says.rate_limited",
	refused = "account.api.says.refused",
	failed = "account.api.says.failed",
}

function M.says(word: string?): string
	return ui.t(SAYS[word or "failed"] or SAYS.failed):get()
end

return M
