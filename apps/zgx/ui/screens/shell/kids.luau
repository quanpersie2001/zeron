--!strict

local M = {}

export type Kid = { id: string, parent: string, device: string, child_kind: string?, branch: string?, cwd: string?, checkout: string?, updated: number?, [string]: any }
export type Parent = { id: string, device: string, cwd: string?, checkout: string? }
export type Group = { key: string, branch: string?, cwd: string?, device: string, elsewhere: boolean, cloud: boolean, kids: { Kid } }
export type Tree = { direct: { Kid }, groups: { Group } }

local function trim(path: string): string
	local last = #path
	while last > 0 do
		local c = string.sub(path, last, last)
		if c ~= "/" and c ~= "\\" then
			break
		end
		last -= 1
	end
	if last == 0 and #path > 0 then
		return "/"
	end
	return string.sub(path, 1, last)
end

local function leaf(path: string?): string?
	if path == nil then
		return nil
	end
	return string.match(trim(path), "[^/\\]+$")
end

function M.is_child_thread(c: { child_kind: string? }): boolean
	return c.child_kind == "subagent"
end

function M.title(c: { title: string, child_kind: string? }): string
	return if c.title == "" and M.is_child_thread(c) then ui.t("chat.lane_tab.child_thread"):get() else c.title
end

function M.delegated(kids: { Kid }): { Kid }
	local out: { Kid } = {}
	for _, kid in kids do
		if M.is_child_thread(kid) then
			table.insert(out, kid)
		end
	end
	return out
end

function M.key(device: string, checkout: string?, cwd: string?): string?
	if checkout ~= nil and checkout ~= "" then
		return checkout
	end
	if cwd == nil then
		return nil
	end
	return device .. "\0" .. trim(cwd)
end

function M.tree(parent: Parent, kids: { Kid }): Tree
	local out: Tree = { direct = {}, groups = {} }
	local by_key: { [string]: Group } = {}
	local parent_key = M.key(parent.device, parent.checkout, parent.cwd)
	local del = M.delegated(kids)
	for _, kid in del do
		local key = M.key(kid.device, kid.checkout, kid.cwd)
		if key == nil or key == parent_key then
			table.insert(out.direct, kid)
		else
			local found: Group? = by_key[key]
			if found == nil then
				local made: Group = {
					key = key,
					device = kid.device,
					elsewhere = kid.device ~= parent.device,
					cloud = string.sub(kid.device, 1, 6) == "cloud-",
					kids = {},
				}
				found = made
				by_key[key] = made
				table.insert(out.groups, made)
			end
			local group = found :: Group
			table.insert(group.kids, kid)
			if group.branch == nil and kid.branch ~= nil then
				group.branch = kid.branch
			end
			if group.cwd == nil and kid.cwd ~= nil then
				group.cwd = kid.cwd
			end
		end
	end
	-- A group earns its header only when it gathers two or more children: a lone child
	-- stands directly under its parent, its own row already naming its branch and machine.
	local lone: { [string]: boolean } = {}
	local groups: { Group } = {}
	for _, g in out.groups do
		if #g.kids == 1 then
			lone[g.kids[1].id] = true
		else
			table.insert(groups, g)
		end
	end
	if next(lone) ~= nil then
		local direct: { Kid } = {}
		for _, kid in del do
			local key = M.key(kid.device, kid.checkout, kid.cwd)
			if key == nil or key == parent_key or lone[kid.id] then
				table.insert(direct, kid)
			end
		end
		out.direct, out.groups = direct, groups
	end
	return out
end

function M.label(g: Group, name_of: (device: string) -> string?): string
	local name = g.branch or leaf(g.cwd) or "?"
	if g.cloud then
		return require("@ds/locale").s("workspace.cloud_group", { name = name })
	end
	if g.elsewhere then
		return name .. " · " .. (name_of(g.device) or g.device)
	end
	return name
end

return M
