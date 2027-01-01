local state = require("@screens/onboarding/state")
local actions = require("@screens/onboarding/actions")
local api = require("@account/api")

local function nowhere(): any
	return { after = function() end }
end
api.onboarded = nowhere :: any
api.choose_org = nowhere :: any

local failures: { string } = {}
local current = ""

local function same(a: any, b: any): boolean
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b
	end
	if #a ~= #b then
		return false
	end
	for i = 1, #a do
		if a[i] ~= b[i] then
			return false
		end
	end
	return true
end

local function show(v: any): string
	if type(v) == "table" then
		return "{" .. table.concat(v, ", ") .. "}"
	end
	return tostring(v)
end

local function expect(actual: any)
	local function check(wanted: any)
		if not same(actual, wanted) then
			table.insert(failures, `{current}: got {show(actual)}, wanted {show(wanted)}`)
		end
	end
	return { to_be = check, to_equal = check }
end

local function test(name: string, body: () -> ())
	current = name
	local ok, err = pcall(body)
	if not ok then
		table.insert(failures, `{name}: {err}`)
	end
end

type Run = {
	path: string,
	passed: { string }?,
}

local function run(r: Run): string
	state.path:set(r.path :: any)
	state.device_done:set({})
	state.step:set("signin")
	actions.start_run(r.passed or {})
	return state.step:peek()
end

local function forward(from: string): { string }
	state.step:set(from :: any)
	local seen = { from }
	for _ = 1, 12 do
		if state.step:peek() == "done" then
			break
		end
		actions.next()
		table.insert(seen, state.step:peek())
	end
	return seen
end

local function backward(from: string): { string }
	state.step:set(from :: any)
	local seen = { from }
	for _ = 1, 12 do
		local before = state.step:peek()
		actions.back()
		if state.step:peek() == before then
			break
		end
		table.insert(seen, state.step:peek())
	end
	return seen
end

test("a new account opens on the look and goes through personal setup steps", function()
	expect(run { path = "signed_in" }).to_be("appearance")
	expect(forward("appearance")).to_equal({ "appearance", "providers", "done" })
end)

test("a signed-in account goes back through setup steps, never to Sign in", function()
	run { path = "signed_in" }
	expect(backward("done")).to_equal({ "done", "providers", "appearance" })
end)

test("a returning account opens on its first page left, and Back still works", function()
	local first = run {
		path = "signed_in",
		passed = { "appearance" },
	}
	expect(first).to_be("providers")
	expect(backward("providers")).to_equal({ "providers", "appearance" })
	expect(forward("appearance")).to_equal({ "appearance", "providers", "done" })
end)

test("a page finished on this computer counts at the start too", function()
	state.path:set("signed_in")
	state.device_done:set({ appearance = true })
	state.step:set("signin")
	actions.start_run({})
	expect(state.step:peek()).to_be("providers")
	expect(backward("providers")).to_equal({ "providers", "appearance" })
end)

test("without an account: the look, the agents, done, and back to Sign in", function()
	expect(run { path = "skipped" }).to_be("appearance")
	expect(forward("appearance")).to_equal({ "appearance", "providers", "done" })
	expect(backward("done")).to_equal({ "done", "providers", "appearance", "signin" })
end)

test("an account that finished every page opens on done, and Back still works", function()
	local first = run {
		path = "signed_in",
		passed = { "appearance", "providers" },
	}
	expect(first).to_be("done")
	expect(backward("done")).to_equal({ "done", "providers", "appearance" })
end)

test("the dots count every step and never move", function()
	run { path = "signed_in" }
	local _, all = state.position("appearance")
	expect(all).to_be(3)
	local n, count = state.position("providers")
	expect(count).to_be(3)
	expect(n).to_be(2)
	run { path = "skipped" }
	local _, few = state.position("providers")
	expect(few).to_be(3)
	local last = state.position("done")
	expect(last).to_be(3)
end)

return ui.text {
	id = "result",
	if #failures == 0 then "ok" else table.concat(failures, "\n"),
}
