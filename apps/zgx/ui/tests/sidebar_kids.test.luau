local kids = require("../screens/shell/kids")

local function ids(list: { any }): string
	local out = {}
	for _, kid in list do
		table.insert(out, kid.id)
	end
	return table.concat(out, ",")
end

local function sub(id: string, device: string, extra: { [string]: any }?): kids.Kid
	local kid: kids.Kid = { id = id, parent = "p", device = device, child_kind = "subagent" }
	for key, value in extra or {} do
		(kid :: any)[key] = value
	end
	return kid
end

local function group(key: string, extra: { [string]: any }?): kids.Group
	local g: kids.Group = { key = key, device = "mac", elsewhere = false, cloud = false, kids = {} }
	for key, value in extra or {} do
		(g :: any)[key] = value
	end
	return g
end

test("sidebar kids: only subagent children are delegated, in input order", function()
	local picked = kids.delegated({
		sub("one", "mac"),
		{ id = "side", parent = "p", device = "mac", child_kind = "side" },
		{ id = "plain", parent = "p", device = "mac" },
		sub("two", "mac"),
	})
	expect(ids(picked)).to_be("one,two")
end)

test("sidebar kids: a checkout is the key, else device and a trimmed cwd, else nil", function()
	expect(kids.key("mac", "checkout-1", "/work/elsewhere")).to_be("checkout-1")
	expect(kids.key("mac", "", "/work/app")).to_be(`mac{string.char(0)}/work/app`)
	expect(kids.key("mac", nil, "/work/app/")).to_be(`mac{string.char(0)}/work/app`)
	expect(kids.key("mac", nil, "/work/app\\")).to_be(`mac{string.char(0)}/work/app`)
	expect(kids.key("mac", nil, "///")).to_be(`mac{string.char(0)}/`)
	expect(kids.key("mac", nil, nil)).to_be(nil)
end)

test("sidebar kids: the parent's own checkout stays direct, another checkout groups", function()
	local parent: kids.Parent = { id = "p", device = "mac", checkout = "checkout-parent" }
	local tree = kids.tree(parent, {
		sub("same", "mac", { checkout = "checkout-parent" }),
		sub("other", "mac", { checkout = "checkout-other", branch = "bb/l42-deploy" }),
		sub("another", "mac", { checkout = "checkout-other" }),
	})
	expect(ids(tree.direct)).to_be("same")
	expect(#tree.groups).to_be(1)
	expect(tree.groups[1].key).to_be("checkout-other")
	expect(ids(tree.groups[1].kids)).to_be("other,another")
end)

test("sidebar kids: without a checkout device and cwd make the key, per device, trailing slashes ignored", function()
	local parent: kids.Parent = { id = "p", device = "mac", cwd = "/work/app" }
	local tree = kids.tree(parent, {
		sub("same-path", "mac", { cwd = "/work/app/" }),
		sub("mac-one", "mac", { cwd = "/work/other/" }),
		sub("box-one", "box", { cwd = "/work/other" }),
		sub("mac-two", "mac", { cwd = "/work/other" }),
		sub("box-two", "box", { cwd = "/work/other/" }),
	})
	expect(ids(tree.direct)).to_be("same-path")
	expect(#tree.groups).to_be(2)
	expect(tree.groups[1].device).to_be("mac")
	expect(ids(tree.groups[1].kids)).to_be("mac-one,mac-two")
	expect(tree.groups[2].device).to_be("box")
	expect(ids(tree.groups[2].kids)).to_be("box-one,box-two")
end)

test("sidebar kids: a child without any key sits directly under its parent", function()
	local parent: kids.Parent = { id = "p", device = "mac", checkout = "checkout-parent" }
	local tree = kids.tree(parent, {
		sub("no-key", "mac"),
		sub("grouped", "mac", { checkout = "checkout-other" }),
		sub("beside", "mac", { checkout = "checkout-other" }),
	})
	expect(ids(tree.direct)).to_be("no-key")
	expect(ids(tree.groups[1].kids)).to_be("grouped,beside")
end)

test("sidebar kids: a child alone in its checkout needs no group, and keeps its place among the direct ones", function()
	local parent: kids.Parent = { id = "p", device = "mac", checkout = "checkout-parent" }
	local tree = kids.tree(parent, {
		sub("first", "mac", { checkout = "checkout-parent" }),
		sub("alone", "mac", { checkout = "checkout-other" }),
		sub("last", "mac", { checkout = "checkout-parent" }),
	})
	expect(#tree.groups).to_be(0)
	expect(ids(tree.direct)).to_be("first,alone,last")
end)

test("sidebar kids: groups take their first child's place and keep their children in input order", function()
	local parent: kids.Parent = { id = "p", device = "mac", checkout = "checkout-parent" }
	local tree = kids.tree(parent, {
		sub("b-first", "mac", { checkout = "checkout-b", cwd = "/work/b" }),
		sub("a-first", "mac", { checkout = "checkout-a", branch = "bb/a" }),
		sub("b-second", "mac", { checkout = "checkout-b", branch = "bb/b" }),
		sub("a-second", "mac", { checkout = "checkout-a" }),
	})
	expect(#tree.groups).to_be(2)
	expect(tree.groups[1].key).to_be("checkout-b")
	expect(tree.groups[2].key).to_be("checkout-a")
	expect(ids(tree.groups[1].kids)).to_be("b-first,b-second")
	expect(ids(tree.groups[2].kids)).to_be("a-first,a-second")
	expect(tree.groups[1].branch).to_be("bb/b")
	expect(tree.groups[1].cwd).to_be("/work/b")
	expect(tree.groups[2].branch).to_be("bb/a")
end)

test("sidebar kids: a group knows when it is elsewhere or in Cloud", function()
	local parent: kids.Parent = { id = "p", device = "mac" }
	local tree = kids.tree(parent, {
		sub("here", "mac", { checkout = "here" }),
		sub("there", "box", { checkout = "there" }),
		sub("cloud", "cloud-1", { checkout = "cloud" }),
		sub("here-too", "mac", { checkout = "here" }),
		sub("there-too", "box", { checkout = "there" }),
		sub("cloud-too", "cloud-1", { checkout = "cloud" }),
	})
	expect(tree.groups[1].elsewhere).to_be(false)
	expect(tree.groups[1].cloud).to_be(false)
	expect(tree.groups[2].elsewhere).to_be(true)
	expect(tree.groups[3].elsewhere).to_be(true)
	expect(tree.groups[3].cloud).to_be(true)
end)

test("sidebar kids: labels use branch, then the cwd's folder, then a question mark", function()
	local function no_name(_: string): string?
		return nil
	end
	expect(kids.label(group("a", { branch = "bb/l42-deploy", cwd = "/work/other" }), no_name)).to_be("bb/l42-deploy")
	expect(kids.label(group("b", { cwd = "/work/l42-deploy" }), no_name)).to_be("l42-deploy")
	expect(kids.label(group("c", { cwd = "/work/l42-deploy/" }), no_name)).to_be("l42-deploy")
	expect(kids.label(group("d"), no_name)).to_be("?")
end)

test("sidebar kids: labels name another machine when known, its id when not, and Cloud first", function()
	local elsewhere = group("a", { branch = "bb/l42-deploy", device = "box", elsewhere = true })
	expect(kids.label(elsewhere, function(device: string): string?
		return if device == "box" then "devbox" else nil
	end)).to_be("bb/l42-deploy · devbox")
	expect(kids.label(elsewhere, function(_: string): string?
		return nil
	end)).to_be("bb/l42-deploy · box")
	local cloud = group("b", { branch = "bb/l42-deploy", device = "cloud-1", elsewhere = true, cloud = true })
	expect(kids.label(cloud, function(_: string): string?
		return "machine"
	end)).to_be("Cloud · bb/l42-deploy")
end)

test("only registry subagent children are child threads", function()
	expect(kids.is_child_thread({ child_kind = "subagent" })).to_be(true)
	expect(kids.is_child_thread({ child_kind = "side" })).to_be(false)
	expect(kids.is_child_thread({})).to_be(false)
end)
