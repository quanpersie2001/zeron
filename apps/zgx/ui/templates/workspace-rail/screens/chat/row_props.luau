-- The file-card part of the fork's row props. Zeron builds most transcript
-- row props inline; this small adapter exists for callers that centralize
-- them, and for the transcript wiring added with the cards.

local FileLinks = require("@app/screens/chat/file_links")
local FileCards = require("@app/screens/chat/file_cards")

local M = {}

-- Zeron's panel doesn't expose the fork's `shows_file` query, so a card
-- can't be lit as the file already showing there. The open action still
-- works; only the lit state is dropped.
function M.shows_file(_chat: string, _path: string): boolean
	return false
end

-- `props` with the file-card additions: `peek()` is the session unfollowed
-- (a paragraph isn't drawn again as the session moves).
function M.add(props: { [string]: any }, _chat: () -> string?, _session: () -> any, peek: () -> any): { [string]: any }
	if props.open_link or props.open_path then
		props.file_link = function(target: string): boolean
			local s = peek()
			local r = FileLinks.resolve(target, if s then s.cwd else nil)
			return r ~= nil
		end
		props.file_cards = FileCards(peek, M.shows_file)
	end
	return props
end

return M
