local function hides(m: any): boolean
	return m.hidden == true and m.custom ~= true
end

-- The models to offer: not those hidden in settings, but always `keep` (the one in use), and all of
-- an agent's when every one of them is hidden.
return function(models: { any }, keep: string?): { any }
	local visible: { [string]: boolean } = {}
	local any_hidden = false
	for _, m in models do
		if hides(m) then
			any_hidden = true
		else
			visible[m.harness or ""] = true
		end
	end
	if not any_hidden then
		return models
	end
	local out = {}
	for _, m in models do
		if not hides(m) or m.value == keep or not visible[m.harness or ""] then
			table.insert(out, m)
		end
	end
	return out
end
