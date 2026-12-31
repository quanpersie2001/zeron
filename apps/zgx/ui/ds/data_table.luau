export type Column = { label: string?, align: ("start" | "center" | "end")?, w: number? }
export type Props = {
	columns: { Column },
	rows: number,
	count: number?,
	cell: (row: number, column: number) -> Node,
	hover: boolean?,
	label: string?,
}

local M = {}

function M.HeaderText(props: { [any]: any }): Node
	local p = table.clone(props)
	p.literal, p.wrap = true, true
	p.text_size = "$zeron.visual.text.sm.size"
	p.line_height = "$zeron.visual.text.sm.line"
	p.weight = "$font.weight.medium"
	p.color = "$text.secondary"
	return ui.text(p)
end

function M.Row(props: { [any]: any }, head: boolean?, hover: boolean?): Node
	local p = table.clone(props)
	p.class = if head then "data-table-head" else "data-table-row"
	p.w_full = true
	if not head then
		p.rounded = "$radius.md"
		p.hover = if hover ~= false then { bg = "$hover" } else nil
	end
	return ui.row(p)
end

function M.Rule(head: boolean?): Node
	return ui.div { h = 1, shrink = 0, mx = "$space.3", bg = if head then "$border" else "$border.subtle" }
end

local JUSTIFY = { start = "start", center = "center", ["end"] = "end" }

local function render(props: Props): Node
	local columns = props.columns
	local count = math.max(props.count or 0, #columns)
	local hover = props.hover ~= false
	local space = ui.theme.get("space.3")
	local pad = if type(space) == "number" then space else 12
	local function cell(c: number, content: Node): Node
		local col = columns[c] or {}
		return ui.row {
			min_w = 0,
			grow = if col.w then 0 else 1,
			basis = if col.w then nil else 0,
			shrink = if col.w then 0 else 1,
			w = if col.w then ui.raw(col.w, "the column's width, as the data asks") else nil,
			px = "$space.3",
			py = "$space.2",
			items = "start",
			justify = JUSTIFY[col.align or "start"],
			overflow = "hidden",
			content,
		}
	end
	local out: { Node } = {}
	local labelled = false
	for _, col in columns do
		if col.label and col.label ~= "" then
			labelled = true
		end
	end
	if labelled then
		local head: { Node } = {}
		for c = 1, count do
			local col = columns[c] or {}
			table.insert(
				head,
				cell(
					c,
					M.HeaderText {
						col.label or "",
						min_w = 0,
					}
				)
			)
		end
		table.insert(out, M.Row({ head }, true))
	end
	for r = 1, props.rows do
		if r > 1 or labelled then
			table.insert(out, M.Rule(r == 1))
		end
		local cells: { Node } = {}
		for c = 1, count do
			table.insert(cells, cell(c, props.cell(r, c)))
		end
		table.insert(out, M.Row({ cells }, false, hover))
	end
	return ui.column {
		class = "data-table",
		role = "group",
		label = props.label,
		mx = ui.raw(-pad, "a cell's padding: the first column's text on the words' edge"),
		self = "stretch",
		out,
	}
end

return setmetatable(M, { __call = function(_, props: Props): Node return render(props) end })
