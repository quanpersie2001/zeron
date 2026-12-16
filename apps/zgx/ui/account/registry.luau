local M = {}

export type Agent = {
	id: string,
	harness: string,
	name: string,
	version: string,
	about: string,
	by: string,
	license: string?,
	source: string?,
	source_url: string?,
	website: string?,
	kind: string?,
	readiness: string,
	host: string?,
	checksum: boolean?,
	built_in: string?,
	added: string?,
	adding: boolean,
	delisted: boolean,
	own: boolean?,
	icon: string?,
}
export type Now = { state: string, offline: boolean, agents: { Agent } }

M.now = ui.shared("acp_registry", { state = "looking", offline = false, agents = {} } :: Now)

function M.load(refresh: boolean?)
	ui.invoke("acp_registry.load", refresh == true)
end

function M.add(id: string): any
	return ui.call("acp_registry.add", id)
end

function M.remove(id: string): any
	return ui.call("acp_registry.remove", id)
end

function M.add_own(name: string, command: string, env: string): any
	return ui.call("acp_registry.add_own", { name = name, command = command, env = env })
end

function M.rename_own(id: string, name: string): any
	return ui.call("acp_registry.rename_own", { id = id, name = name })
end

function M.find(id: string): Agent?
	for _, a in M.now:get().agents do
		if a.id == id then
			return a
		end
	end
	return nil
end

function M.of_harness(harness: string): Agent?
	local id = string.match(harness, "^acp%.(.+)$")
	return if id then M.find(id) else nil
end

return M
