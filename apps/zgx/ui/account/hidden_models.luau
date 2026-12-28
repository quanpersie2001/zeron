local M = {}
M.visible = require("@ds/visible_models")

local function hides(m: any): boolean
	return m.hidden == true and m.custom ~= true
end

-- New side chats inherit a parent's model unless it's hidden. A missing
-- model may still arrive with the rest of the catalog.
function M.seed(models: { any }, harness: string, inherited: string?): string?
	local first, first_visible = nil, nil
	local hidden = false
	for _, row in models do
		if row.harness == harness then
			first = first or row.value
			if not hides(row) then
				first_visible = first_visible or row.value
			elseif row.value == inherited then
				hidden = true
			end
		end
	end
	return if inherited and not hidden then inherited else first_visible or first
end

function M.apply_catalog(harness: string, id: string, on: boolean, device: string?)
	local writes = require("@account/agent_model_writes")
	writes.apply_catalog(harness, device, "hidden", { [`{harness}/{id}`] = on })
end

return M
