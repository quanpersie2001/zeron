local state = require("./state")
local auth = require("@account/auth")
local api = require("@account/api")
local material = require("@ds/material")
local palettes = require("@ds/palettes")

local M = {}

function M.go(step: state.Step)
	state.step:set(step)
end

local function index(step: state.Step): number?
	return table.find(state.order(), step)
end

function M.next()
	local step = state.step:peek()
	M.finished(step)
	local order = state.order()
	local past = false
	for _, s in state.PATHS[state.path:peek()] do
		if past and table.find(order, s) then
			state.step:set(s)
			return
		end
		past = past or s == step
	end
end

function M.back()
	local step = state.step:peek()
	local order = state.order()
	local i = index(step) or 1
	while i > 1 do
		i -= 1
		local s = order[i]
		local signin = s == "signin" and state.path:peek() == "signed_in"
		if not signin then
			state.step:set(s)
			return
		end
	end
end

local asking = false
function M.asking(): boolean
	return asking
end

function M.start_sign_in(kind: state.Account)
	state.account:set(kind)
	state.signin:set("waiting")
	asking = true
	auth.sign_in(kind, function(user, failure)
		if not user then
			asking = false
		end
		if user then
			M.signed_in()
		elseif failure == "cancelled" then
			state.signin:set("ready")
		else
			M.sign_in_failed()
		end
	end)
end

function M.cancel_sign_in()
	auth.cancel()
	asking = false
	state.signin:set("ready")
end

local ASK = 4000

function M.signed_in()
	state.path:set("signed_in")
	local pending = 2
	local account_done: { string } = {}
	local went = false
	asking = true
	local function go()
		if went then
			return
		end
		went = true
		asking = false
		M.start_run(account_done)
		state.signin:set("ready")
	end
	local function answered()
		pending -= 1
		if pending == 0 then
			go()
		end
	end
	ui.after(ASK, go)
	api.onboarding():after(function(ids: { string })
		account_done = ids
		answered()
	end, answered)
	local current_org = (auth.account:peek() :: any).organization_id
	if current_org and current_org ~= "" then
		state.last_org:set(current_org)
		answered()
	else
		api.orgs():after(function(orgs: { api.Org })
			local org = M.existing_org(orgs)
			if org then
				M.work_in(org)
			end
			answered()
		end, answered)
	end
end

function M.start_run(account_done: { string })
	local passed: { [string]: boolean } = {}
	if not state.replay then
		for _, id in account_done do
			passed[id] = true
		end
		for id, done in state.device_done:peek() do
			passed[id] = done
		end
	end
	state.passed:set(passed)
	local first: state.Step? = nil
	for _, s in state.order() do
		if s ~= "signin" and not passed[s] then
			first = s
			break
		end
	end
	state.step:set(first or "done")
end

function M.finished(step: state.Step)
	local scope = state.PAGES[step]
	if scope == "device" then
		local done = table.clone(state.device_done:peek())
		done[step] = true
		state.device_done:set(done)
	elseif scope == "account" and state.path:peek() == "signed_in" then
		api.onboarded({ step }):after(function() end, function() end)
	end
end

function M.existing_org(orgs: { api.Org }): api.Org?
	local last = state.last_org:peek()
	for _, o in orgs do
		if o.organization_id == last then
			return o
		end
	end
	for _, o in orgs do
		if o.role == "admin" then
			return o
		end
	end
	return orgs[1]
end

function M.work_in(org: api.Org)
	state.last_org:set(org.organization_id)
	api.choose_org(org.organization_id):after(function() end, function() end)
end

function M.skip_sign_in()
	state.path:set("skipped")
	M.start_run({})
end

function M.sign_in_failed()
	state.signin:set("failed")
end

function M.signed_out()
	state.signin:set("ready")
	state.path:set("skipped")
	state.step:set("signin")
end

function M.apply_scheme(mode: state.Appearance)
	if mode == "system" then
		ui.theme.follow_system { dark = palettes.scheme.dark, light = palettes.scheme.light }
		ui.invoke("appearance", ui.null)
	else
		ui.theme.follow_system(false)
		ui.theme.current:set(if mode == "dark" then palettes.scheme.dark else palettes.scheme.light)
		ui.invoke("appearance", mode == "dark")
	end
end

function M.appearance(mode: state.Appearance)
	state.appearance:set(mode)
	M.apply_scheme(mode)
end

M.frosted = material.frosted

function M.finish()
	if state.path:peek() == "signed_in" and #state.NEWS > 0 then
		api.onboarded(state.NEWS):after(function() end, function() end)
	end
	ui.invoke("app.open_main")
end

return M
