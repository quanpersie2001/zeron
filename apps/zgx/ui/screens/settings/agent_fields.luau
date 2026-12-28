-- Settings → Providers → an agent's Runtime fields, in the order they show; the engine says which ones an agent has

local M = {}

export type Field = {
	name: string,
	key: string,
	kind: string,
	label: string,
	terms: string,
	placeholder: string?,
	description: string?,
}

M.LIST = {
	{
		name = "binary",
		key = "binary_path",
		kind = "path",
		label = "settings.providers.runtime.binary",
		terms = "settings.providers.runtime.binary_terms",
		placeholder = "settings.providers.runtime.binary_placeholder",
	},
	{
		name = "args",
		key = "launch_args",
		kind = "args",
		label = "settings.providers.runtime.args",
		terms = "settings.providers.runtime.args_terms",
	},
	{
		name = "env",
		key = "env_vars",
		kind = "env",
		label = "settings.providers.env_vars.label",
		terms = "settings.providers.env_vars.terms",
	},
} :: { Field }

M.OPTIONS = { "config_dir", "auto_compact_window", "sign_in_method" }

for _, key in M.OPTIONS do
	local base = `settings.providers.runtime.options.{key}`
	table.insert(M.LIST, {
		name = key,
		key = key,
		kind = "option",
		label = `{base}.label`,
		terms = `{base}.terms`,
		placeholder = `{base}.placeholder`,
		description = `{base}.description`,
	})
end

function M.named(name: string): Field?
	for _, f in M.LIST do
		if f.name == name then
			return f
		end
	end
	return nil
end

function M.keyed(key: string?): Field?
	for _, f in M.LIST do
		if f.key == key then
			return f
		end
	end
	return nil
end

function M.of_view(v: any): { string }?
	if type(v) ~= "table" then
		return nil
	end
	local out = {}
	for _, f in M.LIST do
		if type(v.fields) == "table" then
			if table.find(v.fields, f.name) then
				table.insert(out, f.name)
			end
		elseif v.supported == true and f.kind ~= "option" then
			table.insert(out, f.name)
		end
	end
	return out
end

function M.search_rows(section: any): { any }
	local out = {}
	for _, f in M.LIST do
		table.insert(out, { key = f.key, title = ui.t(f.label), section = section, terms = ui.t(f.terms) })
	end
	return out
end

return M
