local M = {}

M.hidden = ui.persist("model_hidden", {} :: { [string]: boolean })

function M.is(value: string?): boolean
	return value ~= nil and M.hidden:get()[value] == true
end

function M.set(value: string, on: boolean)
	local now = table.clone(M.hidden:peek())
	now[value] = if on then true else nil
	M.hidden:set(now)
end

function M.visible(models: { any }, keep: string?): { any }
	local hidden = M.hidden:get()
	local totals: { [string]: number } = {}
	local hidden_in: { [string]: number } = {}
	local any_hidden = false
	for _, m in models do
		local h = m.harness or ""
		totals[h] = (totals[h] or 0) + 1
		if hidden[m.value] == true then
			any_hidden = true
			hidden_in[h] = (hidden_in[h] or 0) + 1
		end
	end
	if not any_hidden then
		return models
	end
	local out: { any } = {}
	for _, m in models do
		local h = m.harness or ""
		local all_hidden = (totals[h] or 0) > 0 and (hidden_in[h] or 0) == totals[h]
		if all_hidden or hidden[m.value] ~= true or m.value == keep then
			table.insert(out, m)
		end
	end
	return out
end

return M
