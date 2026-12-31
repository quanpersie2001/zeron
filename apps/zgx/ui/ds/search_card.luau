local locale = require("@self/locale")
local control = require("@self/control")
local material = require("@self/material")
local motion = require("@self/motion")
local SearchField = require("@self/search_field")
local EmptyState = require("@self/empty_state")
local skeleton = require("@self/skeleton")

-- Standalone so templates with an older @ds/settings can still open agent settings.
local M = {}
local SEARCH_INK = 1.5
M.TEXT_INSET = 17

function M.Rule(): Node
	return ui.div {
		class = "settings-rule",
		h = 1,
		w_full = true,
		shrink = 0,
		bg = "$zeron.settings.rule",
		aria_hidden = true,
	}
end

function M.Later(on: () -> boolean, row: Node): Node
	return ui.show(on, ui.column { w_full = true, M.Rule(), row })
end

M.CatalogRow = ui.component(function(props: { row: Node, over: State<boolean>? }): Node
	local over = props.over or ui.use_state(false)
	return ui.column {
		class = "catalog-row",
		w_full = true,
		bg = function(): string
			return if over:get() then "$hover" else "#00000000"
		end,
		on_hover = function(inside: boolean)
			over:set(inside)
		end,
		props.row,
	}
end)
local CatalogRow = M.CatalogRow

export type EachOptions = { key: (item: any) -> any, wash: boolean? }

function M.each_row(list: State<{ any }>, row: (item: any, i: number, now: State<any>) -> Node, opts: EachOptions): Node
	local key = opts.key
	local function first(item: any): boolean
		local head = list:get()[1]
		return head ~= nil and key(head) == key(item)
	end
	return ui.each(list, function(item: any, i: number, now: State<any>): Node
		return ui.column {
			w_full = true,
			ui.show(function(): boolean
				return not first(item)
			end, M.Rule()),
			if opts.wash then CatalogRow { row = row(item, i, now) } else row(item, i, now),
		}
	end, { key = key, w_full = true })
end

function M.catalog_motion(): PresenceOptions
	return {
		w_full = true,
		enter = { opacity = { 0, 1 }, duration = motion.ms(motion.FADE) },
		exit = { opacity = 0, duration = motion.ms(motion.FADE / 2) },
		mode = "wait",
	}
end

export type SearchCardProps = {
	search: { value: State<string>, placeholder: string | Message, trail: Node? },
	status: () -> string,
	found: State<{ any }>,
	row: (item: any, i: number, now: State<any>) -> Node,
	key: (item: any) -> any,
	none: (tab: string) -> Node,
	footer: Node?,
	page_size: number?,
}

function M.SearchCard(props: SearchCardProps, tab: State<string>?): Node
	local query = props.search.value
	local page = ui.use_state(1)
	local size = props.page_size
	local pages = ui.computed(function(): number
		return if size then math.max(1, math.ceil(#props.found:get() / size)) else 1
	end)
	local previous_query = query:peek()
	ui.effect(function()
		local q = query:get()
		local count = pages:get()
		if q ~= previous_query then page:set(1); previous_query = q
		elseif page:peek() > count then page:set(count) end
	end)
	local visible = if size then ui.computed(function(): { any }
		local rows = props.found:get()
		local first = (page:get() - 1) * (size :: number) + 1
		return table.move(rows, first, math.min(#rows, first + (size :: number) - 1), 1, {})
	end) else props.found
	local function said(node: Node): Node
		return ui.column { w_full = true, py = "$space.6", px = "$space.4", node }
	end
	local function nomatch(): Node
		return said(EmptyState {
			icon = "search",
			title = locale.t("ds.settings.catalog.nothing_matches", { query = query }),
			body = if tab then locale.t("ds.settings.catalog.try_another") else nil,
			size = "sm",
			action = {
				label = locale.t("ds.settings.catalog.clear_search"),
				on_click = function()
					query:set("")
				end,
			},
		})
	end
	local function inside(key: string): Node
		if key == "loading" then
			return ui.column {
				w_full = true,
				skeleton.Row { trail = 40 },
				M.Rule(),
				skeleton.Row { title = 96, line = 280, trail = 40 },
				M.Rule(),
				skeleton.Row { title = 120, line = 200, trail = 40 },
			}
		end
		if string.match(key, "^nomatch:") then
			return nomatch()
		end
		local empty = string.match(key, "^none:(.*)")
		if empty then
			return said(props.none(empty))
		end
		return M.each_row(visible, props.row, { key = props.key, wash = true })
	end
	local search = ui.row {
		w_full = true,
		shrink = 0,
		p = "$space.1",
		items = "center",
		theme = { radius = { md = control.nest("$radius.xl", 1, "$space.1") } },
		SearchField {
			value = query,
			placeholder = props.search.placeholder,
			name = props.search.placeholder,
			size = "sm",
			quiet = true,
			grow = 1,
			pl = M.TEXT_INSET - 1 - ((ui.theme.get("space.1") :: number?) or 4) - SEARCH_INK,
		},
		props.search.trail,
	}
	return ui.column {
		id = "catalog-card",
		w_full = true,
		rounded = "$radius.xl",
		bg = material.pick("$zeron.settings.tint", "$zeron.settings.card"),
		border = 1,
		border_color = "$zeron.settings.edge",
		overflow = "hidden",
		search,
		M.Rule(),
		if size then ui.show(function(): boolean return pages:get() > 1 end, function(): Node
			local Button = require("@self/button")
			return ui.column { w_full = true, M.Rule(), ui.row {
				w_full = true, p = "$space.2", gap = "$space.2", items = "center",
				Button { size = "sm", tone = "ghost", label = locale.t("ds.search_card.previous_page"),
					disabled = function(): boolean return page:get() <= 1 end,
					on_click = function() page:add(-1) end, locale.t("ds.search_card.previous_page") },
				ui.text { grow = 1, align = "center", text_size = "$font.size.sm", color = "$text.secondary",
					locale.t("ds.search_card.page", { page = page, pages = pages }) },
				Button { size = "sm", tone = "ghost", label = locale.t("ds.search_card.next_page"),
					disabled = function(): boolean return page:get() >= pages:get() end,
					on_click = function() page:add(1) end, locale.t("ds.search_card.next_page") },
			} }
		end) else nil,
		ui.presence(function(): string
			local s = props.status()
			local count = #props.found:get()
			local which = if tab then tab:get() else ""
			if count > 0 then
				-- ui.each owns membership changes; only switch lists across tabs.
				return if tab then `list:{which}` else "list"
			elseif s ~= "ready" then
				return "loading"
			end
			return if query:get() ~= "" then `nomatch:{which}` else `none:{which}`
		end, inside, M.catalog_motion()),

		props.footer,
	}
end

return M
