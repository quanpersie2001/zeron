-- Model choice for a fresh draft, shared by all composer layouts.
local agents = require("@account/agents")
local cloud = require("@account/cloud")
local favorites = require("@account/model_favorites")
local hidden = require("@account/hidden_models")
local sessions = require("@account/sessions")
local usage = require("@account/usage_fallback")
local shared = require("@app/screens/chat/shared")
local store = require("@app/screens/chat/store")
local Where = require("@app/screens/chat/where")
local ComposerAtoms = require("@ds/composer_atoms")
local Draft = require("@ds/draft_text")
local ds = require("@ds")

local M = {}

local function row_for(models: { ds.Model }, value: string?): ds.Model?
	for _, m in models do
		if m.value == value then
			return m
		end
	end
	return nil
end

local function default_of(models: { ds.Model }, harness: string?): ds.Model?
	local first, marked = nil, nil
	for _, m in models do
		harness = harness or m.harness
		if m.harness == harness then
			if m.user_default then
				return m
			end
			if m.default then
				marked = marked or m
			end
			first = first or m
		end
	end
	return marked or first
end

-- A saved choice may name an agent whose models haven't arrived yet.
function M.user_default(models: { ds.Model }, value: string?): (ds.Model?, boolean)
	local row = row_for(models, value)
	local harness = if row then row.harness else string.match(value or "", "^([^/]+)/")
	local preferred = if harness then default_of(models, harness) else nil
	return if preferred and preferred.user_default then preferred else nil, preferred ~= nil
end

function M.replacement(models: { ds.Model }, picked: string?): ds.Model?
	local visible = hidden.visible(models)
	if row_for(visible, picked) then
		return nil
	end
	local previous = row_for(models, picked)
	return default_of(visible, if previous then previous.harness else nil)
end

local function started(): boolean
	shared.atoms:get()
	return Draft.has_text(shared.text) or #shared.cargo:get() > 0
		or #ComposerAtoms.live(shared.atoms) > 0 or next(shared.quotes:get()) ~= nil
end

local function account_key(device: string?): string
	if device then
		for _, d in sessions.devices:get() do
			if d.here and device == d.id then
				return ""
			end
		end
		if device == cloud.device() then
			return Where.CLOUD
		end
	end
	return device or ""
end

local OFFER = "chat.composer.usage_offer_account"
local APPLIED = "chat.composer.usage_fallback_applied"

-- A temporary fallback must not become tomorrow's remembered default.
type Original = { model: string, effort: string?, target: string }
local shadow = ui.state("chat_composer_usage_fallback_shadow", nil :: Original?)
function M.remember(picked: { [string]: any })
	local original = shadow:peek()
	if original and picked.model == original.target then
		picked.model, picked.effort = original.model, original.effort
	end
end

local function fallback_row(c: store.Catalog, value: string): ds.Model?
	local fallback = c.usage_fallback
	if fallback then
		for _, row in hidden.visible(c.models) do
			if row.harness == fallback.harness and (row.value == value or row.value == fallback.model) then
				return row
			end
		end
	end
	return nil
end

local function agent_label(c: store.Catalog, id: string): string
	for _, h in c.harnesses do
		if h.id == id then
			return h.label or id
		end
	end
	return id
end

function M.bind(b: {
	open: () -> store.Session?,
	session: State<string?>,
	was: State<string?>,
	model: State<string?>,
	effort: State<string?>,
	notice: State<any>,
	device: () -> string?,
	shows_catalog_of: (string?) -> boolean,
})
	local model, effort, notice = b.model, b.effort, b.notice
	local due = ui.state("chat_composer_default_due", true)
	local initial = ui.state("chat_composer_default_for", nil :: string?)
	local seed = ui.state("chat_composer_usage_fallback_for", nil :: string?)

	local function choose(row: ds.Model)
		ui.batch(function()
			model:set(row.value)
			effort:set(row.effort)
		end)
	end

	ui.effect(function()
		favorites.move(store.catalog:get())
	end)
	ui.effect(function()
		local c = store.catalog:get()
		if b.session:get() == nil and c.state == "ready" and model:get() == nil then
			local first = default_of(hidden.visible(c.models))
			if first then
				choose(first)
			end
		end
	end)

	ui.effect(function()
		if b.session:get() ~= nil or b.was:get() ~= nil then
			due:set(true)
			initial:set(nil)
			seed:set(nil)
			shadow:set(nil)
			return
		end
		local c = store.catalog:get()
		local picked = model:peek()
		if not due:get() or c.state ~= "ready" or not picked then
			return
		end
		if not initial:peek() then
			initial:set(picked)
		elseif initial:peek() ~= picked then
			due:set(false)
			return
		end
		if not b.shows_catalog_of(b.device()) then
			return
		end
		local chosen, listed = M.user_default(c.models, picked)
		if not c.complete and not listed then
			return
		end
		due:set(false)
		if chosen and chosen.value ~= picked then
			choose(chosen)
		end
		seed:set(if chosen then chosen.value else picked)
	end)

	ui.effect(function()
		local value = seed:get()
		if not value or value == "" or b.session:get() ~= nil or b.was:get() ~= nil then
			return
		end
		local device = b.device()
		if model:get() ~= value or started() or device == Where.CLOUD or cloud.on_device(device) then
			seed:set(nil)
			return
		end
		local c = store.catalog:get()
		local target_value = usage.fallback_value(c.usage_fallback)
		if c.state ~= "ready" or not c.complete or not b.shows_catalog_of(device) or not target_value then
			return
		end
		local current = row_for(c.models, value)
		if not current then
			seed:set(nil)
			return
		end
		local accounts = agents.on_device:get()[account_key(device)]
		if not accounts then
			return
		end
		local rows = usage.accounts_on(accounts, current.harness, current.provider and current.provider.id)
		local verdict = usage.evaluate(rows, ui.now() / 1000)
		if verdict.pending then
			return
		end
		seed:set(nil)
		if verdict.kind == "offer" then
			notice:set {
				tone = "warning",
				key = OFFER,
				params = { agent = agent_label(c, current.harness), account = verdict.account.email or verdict.account.id },
				action = ui.t("chat.composer.usage_choose_account"):get(),
				action_id = "usage_accounts",
				dismissable = true,
			}
		elseif verdict.kind == "exhausted" then
			local target = fallback_row(c, target_value)
			if target and target.value ~= value then
				shadow:set({ model = value, effort = effort:peek(), target = target.value })
				choose(target)
				notice:set {
					tone = "info",
					key = APPLIED,
					params = { from = current.label or value, to = target.label or target.value },
					dismissable = true,
				}
			end
		end
	end)

	local function implied_model(): string?
		local s = b.open()
		if not s or s.model ~= nil or not s.harness then
			return nil
		end
		local m = default_of(store.catalog:get().models, s.harness)
		return m and m.value
	end

	local function clear_notice()
		local mine = notice:peek()
		if mine and (mine.key == OFFER or mine.key == APPLIED) then
			notice:set(nil)
		end
	end
	return {
		default_model = implied_model,
		models = function(): { ds.Model }
			return hidden.visible(store.catalog:get().models, model:get() or implied_model())
		end,
		update_required = function(): { ds.UpdateRequired }
			return store.catalog:get().update_required or {}
		end,
		on_update_required = function(harness: string)
			ui.call("agents.update", { id = harness, device = store.model_device:get() }):after(function() end, function() end)
		end,
		clear_notice = clear_notice,
		on_model = function(_value: string)
			if b.session:peek() == nil then
				due:set(false)
				seed:set(nil)
			end
			shadow:set(nil)
			clear_notice()
		end,
	}
end

return M
