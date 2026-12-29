-- Zeron's own `/` commands, beside the agent's (crates/ui/src/composer.rs `WorkspaceCommand`, run by shell.rs): each does something in the window rather than goin

local locale = require("@ds/locale")

local M = {}

export type Command = { name: string, detail: string, chat: boolean, takes_text: boolean? }

M.CATALOG = {
	{ name = "model", detail = "Zeron: choose agent, model, and reasoning", chat = false },
	{ name = "new", detail = "Zeron: start a new conversation", chat = false },
	{ name = "resume", detail = "Zeron: search and open conversations", chat = false },
	{ name = "settings", detail = "Zeron: open settings", chat = false },
	{ name = "side", detail = "Zeron: ask in a side chat", chat = true, takes_text = true },
	{ name = "files", detail = "Zeron: open project files", chat = true },
	{ name = "terminal", detail = "Zeron: open a terminal", chat = true },
	{ name = "rename", detail = "Zeron: rename this conversation", chat = true },
	{ name = "stop", detail = "Zeron: stop the active run", chat = true },
} :: { Command }

function M.rows(taken: { [string]: boolean }, in_chat: boolean, side: boolean?): { any }
	local out = {}
	for _, c in M.CATALOG do
		if (c.chat and not in_chat and not (c.name == "side" and side == true)) or (c.name == "side" and side == false) then
			continue
		end
		local name = c.name
		while taken[name] do
			name = `zeron:{name}`
		end
		table.insert(out, {
			value = name,
			label = `/{name}`,
			detail = locale.s(`chat.zeron_commands.{c.name}`),
			icon = "command",
			consume = true,
			zeron = c.name,
			takes_text = c.takes_text,
		})
	end
	return out
end

function M.of_text(text: string, rows: { any }): (string?, string?)
	local token, rest = string.match(text, "^/([%w%./_:%-]+)%s+(.*)$")
	if not token then token = string.match(text, "^/([%w%./_:%-]+)$") end
	if not token then return nil, nil end
	local arg = if rest then string.match(rest, "^%s*(.-)%s*$") else nil
	if arg == "" then arg = nil end
	for _, r in rows do
		if r.zeron and r.value == token and (arg == nil or r.takes_text) then
			return r.zeron, arg
		end
	end
	return nil, nil
end

function M.run(name: string, session: string?, arg: string?)
	local req: any = require
	if name == "model" then
		req("@app/screens/chat/shared").open_model_picker()
	elseif name == "new" then
		req("@app/screens/shell/route").new_chat()
	elseif name == "resume" then
		req("@app/screens/shell/view").palette:set(true)
	elseif name == "settings" then
		req("@app/screens/shell/route").settings()
	elseif name == "side" then
		local lanes = req("@app/screens/chat/lanes")
		lanes.new_side_chat(if session then lanes.side_owner(session) else nil, nil, {
			source = if session then lanes.side_source(session) else nil,
			handoff = if arg then { text = arg, send = true } else nil,
		})
	elseif name == "files" then
		req("@app/screens/panel").show_files()
	elseif name == "terminal" then
		req("@app/screens/panel").show_terminal()
	elseif name == "rename" and session then
		req("@app/screens/shell/sidebar").rename(session)
	elseif name == "stop" and session then
		req("@app/screens/chat/store").interrupt(session)
	end
end

return M
