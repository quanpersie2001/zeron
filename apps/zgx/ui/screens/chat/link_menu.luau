-- A chat's links' context menus where they aren't the web's (ds/markdown's
-- `link_menu`; ds/links makes the entries). A chat mentioned has Open and
-- Copy link (its Zeron link, `zeron://open/…`) as soon as it is asked; a
-- file or folder has what its kind has (screens/chat/links/menu: Open,
-- Reveal, Copy path…), which waits for the host to say what the link names
-- (a menu that says "Looking…" until it does, `Links.Later`). Anything else
-- that isn't a file (a `#section`, a link still arriving) has none: the
-- message's own menu shows.
--
--   transcript { open_link = open, link_menu = LinkMenu(open, function() return store.session:peek() end) }
--
-- `ctx_of`: the page's Ctx (screens/chat/links/context) when it has one
-- (`Links.for_view`'s own); else it is made of the session. `source`: how
-- the links are written ("href", the default; "tool" for a tool row's exact
-- paths, which resolve and cache apart, as `open_path` does).

local Links = require("@ds/links")
local ChatLinks = require("@app/screens/chat/chat_links")
local Context = require("@app/screens/chat/links/context")
local Menu = require("@app/screens/chat/links/menu")
local Open = require("@app/screens/chat/links/open")

return function(open: (target: string) -> (), session: () -> any?, ctx_of: (() -> Context.Ctx?)?, source: string?): (target: string) -> Links.Menu?
	return function(target: string): Links.Menu?
		local chat = ChatLinks.chip_id(target)
		if chat then
			-- (A chat that isn't there any more has nothing to open or to link:
			-- the message's own menu shows.)
			if ChatLinks.listed(chat) == nil then
				return {}
			end
			return Menu.chat(chat, function()
				open(target)
			end)
		end
		if Links.web(target) then
			return nil
		end
		local ctx = if ctx_of then ctx_of() else Context.build(session())
		return Open.menu(target, ctx, source)
	end
end
