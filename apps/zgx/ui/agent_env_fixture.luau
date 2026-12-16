ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local agent_env = require("./screens/settings/agent_env")

local items = ui.state("agent_env_items", {
	{ name = "PLAIN", secret = false, value = "plain-old" },
	{ name = "TOKEN", secret = true },
} :: any)
local mode = ui.state("agent_env_mode", "ok")
local calls = ui.state("agent_env_calls", "")
local said: { string } = {}

local function note_call(text: string)
	table.insert(said, text)
	calls:set(table.concat(said, "\n"))
end

local function encode(patch: any): string
	local out: { string } = {}
	for _, p in patch.put or {} do
		local add = if p.add == nil then "" else ` add={tostring(p.add)}`
		table.insert(out, `put name={p.name} was={p.was or "<nil>"} value={if p.value == nil then "<nil>" else p.value} secret={tostring(p.secret)}{add}`)
	end
	for _, name in patch.remove or {} do
		table.insert(out, `remove:{name}`)
	end
	return table.concat(out, "|")
end

local function apply(patch: any)
	local next_items = {}
	for _, v in items:peek() do
		table.insert(next_items, table.clone(v))
	end
	for _, name in patch.remove or {} do
		for i = #next_items, 1, -1 do
			if next_items[i].name == name then
				table.remove(next_items, i)
			end
		end
	end
	for _, p in patch.put or {} do
		local at: number? = nil
		local old = p.was or p.name
		for i, v in next_items do
			if v.name == old then
				at = i
			end
		end
		local row = if at then next_items[at] else { name = p.name, secret = p.secret, value = nil }
		row.name = p.name
		row.secret = p.secret
		row.problem = nil
		if p.secret then
			row.value = nil
		elseif p.value ~= nil then
			row.value = p.value
		end
		if not at then
			table.insert(next_items, row)
		end
	end
	items:set(next_items)
end

local function save(patch: any): any
	note_call(encode(patch))
	local how = mode:peek()
	return {
		after = function(_self: any, ok: (any) -> (), fail: (any) -> ())
			if how == "ok" then
				apply(patch)
				ok(nil)
			elseif how == "refused" then
				ok({ name = "TOKEN", text = "That name is already taken." })
			elseif how == "pending" then
				return
			else
				fail({ message = "offline" })
			end
		end,
	}
end

local function set_mode(name: string)
	return function()
		mode:set(name)
	end
end

for _, name in { "ok", "refused", "offline", "pending" } do
	ui.command {
		id = `agent_env.{name}`,
		title = `agent_env.{name}`,
		run = set_mode(name),
	}
end

return ui.column {
	w_full = true,
	h_full = true,
	bg = "$zeron.window",
	ds.toast.Host {},
	ui.scroll {
		id = "page",
		w_full = true,
		h_full = true,
		ui.column {
			w_full = true,
			px = "$space.6",
			py = "$space.6",
			agent_env.Section {
				key = "fixture",
				vars = function(): { any }
					return items:get()
				end,
				save = save,
				note = function(): string
					return "Only new runs see these."
				end,
			},
		},
	},
}
