local ds = require("@ds")
local toast = require("@ds/toast")

local M = {}

local save_serial = 0

export type Variable = { name: string, secret: boolean, value: string?, problem: string? }
export type Put = { name: string, was: string?, value: string?, secret: boolean, add: boolean? }
export type Patch = { put: { Put }?, remove: { string }? }
export type Props = {
	key: string,
	vars: () -> { Variable },
	save: (patch: Patch) -> any,
	note: (() -> string)?,
}

local function trim(s: string): string
	return (string.gsub(s, "^%s*(.-)%s*$", "%1"))
end

local function problem(state: State<string>): () -> string?
	return function(): string?
		local e = state:get()
		return if e == "" then nil else e
	end
end

local ERRORS = {
	bad_name = true,
	reserved_name = true,
	use_accounts = true,
	use_sign_in = true,
	use_config_dir = true,
	duplicate = true,
	changed = true,
	bad_value = true,
	value_needed = true,
	too_many = true,
}

function M.problem_text(code: string?, name: string): string?
	if code and ERRORS[code] then
		return ui.t(`settings.providers.env_vars.errors.{code}`, { name = name }):get()
	end
	return nil
end

local function variable_row(now: State<Variable>, edit: (Variable) -> (), remove: (Variable) -> ()): Node
	local function problem_text(): string?
		local item = now:get()
		return M.problem_text(item.problem, item.name)
	end
	return ds.Settings.Row {
		label = function(): string
			return now:get().name
		end,
		truncate = true,
		description = function(): string
			local item = now:get()
			return if item.secret then ui.t("settings.providers.env_vars.masked"):get() else item.value or ""
		end,
		detail = problem_text,
		badge = ui.show(problem_text, ds.Icon { name = "danger-triangle", size = 14, color = "$danger" }),
		control = ui.row {
			gap = "$space.2",
			items = "center",
			ds.IconButton {
				icon = "pen",
				label = function(): string
					return ui.t("settings.providers.env_vars.edit", { name = now:get().name }):get()
				end,
				on_click = function()
					edit(now:peek())
				end,
			},
			ds.IconButton {
				icon = "trash-bin-minimalistic",
				tone = "danger",
				label = function(): string
					return ui.t("settings.providers.env_vars.remove", { name = now:get().name }):get()
				end,
				on_click = function()
					remove(now:peek())
				end,
			},
		},
	}
end

function M.Section(props: Props): Node
	local form_open = ui.state(`{props.key}_env_form_open`, false)
	local editing = ui.state(`{props.key}_env_editing`, nil :: string?)
	local editing_secret = ui.state(`{props.key}_env_editing_secret`, false)
	local form_name = ui.state(`{props.key}_env_form_name`, "")
	local form_value = ui.state(`{props.key}_env_form_value`, "")
	local form_secret = ui.state(`{props.key}_env_form_secret`, true)
	local name_error = ui.state(`{props.key}_env_name_error`, "")
	local value_error = ui.state(`{props.key}_env_value_error`, "")
	local form_busy = ui.state(`{props.key}_env_form_busy`, false)
	local form_save = ui.state(`{props.key}_env_form_save`, "")
	local remove_open = ui.state(`{props.key}_env_remove_open`, false)
	local remove_name = ui.state(`{props.key}_env_remove_name`, nil :: string?)

	local list = ui.computed(props.vars)

	local function clear_draft()
		editing:set(nil)
		editing_secret:set(false)
		form_name:set("")
		form_value:set("")
		form_secret:set(true)
		name_error:set("")
		value_error:set("")
	end

	ui.effect(function()
		if not form_open:get() then
			form_save:set("")
			clear_draft()
		end
	end)

	ui.on_cleanup(function()
		form_open:set(false)
		form_save:set("")
		clear_draft()
		remove_open:set(false)
	end)

	local function open_form(v: Variable?)
		editing:set(if v then v.name else nil)
		editing_secret:set(if v then v.secret else false)
		form_name:set(if v then v.name else "")
		form_value:set(if v and not v.secret then v.value or "" else "")
		form_secret:set(if v then v.secret else true)
		name_error:set("")
		value_error:set("")
		form_busy:set(false)
		form_save:set("")
		form_open:set(true)
	end

	local function open_remove(v: Variable)
		remove_name:set(v.name)
		remove_open:set(true)
	end

	local function submit()
		if form_busy:peek() then
			return
		end
		name_error:set("")
		value_error:set("")
		local name = trim(form_name:peek())
		if name == "" then
			name_error:set(ui.t("settings.providers.env_vars.error_name"):get())
			return
		end
		local old = editing:peek()
		if not old then
			for _, v in props.vars() do
				if v.name == name then
					name_error:set(ui.t("settings.providers.env_vars.errors.duplicate", { name = name }):get())
					return
				end
			end
		end
		local was_secret = editing_secret:peek()
		local secret = form_secret:peek()
		local typed = form_value:peek()
		if old and was_secret and not secret and typed == "" then
			value_error:set(ui.t("settings.providers.env_vars.error_secret_value"):get())
			return
		end
		local put: Put = { name = name, secret = secret }
		if old then
			put.was = old
		else
			put.add = true
		end
		if not (was_secret and secret and typed == "") then
			put.value = typed
		end
		save_serial += 1
		local submission = tostring(save_serial)
		form_save:set(submission)
		form_busy:set(true)
		props.save({ put = { put } }):after(function(reply: any)
			if form_save:peek() ~= submission then
				return
			end
			form_save:set("")
			form_busy:set(false)
			if reply == nil then
				form_open:set(false)
			elseif
				reply.code == "bad_value"
				or reply.code == "value_needed"
				or reply.code == "too_long"
			then
				value_error:set(reply.text)
			else
				name_error:set(reply.text)
			end
		end, function()
			if form_save:peek() ~= submission then
				return
			end
			form_save:set("")
			form_busy:set(false)
			toast.show { title = ui.t("settings.engine.couldnt_save"):get(), tone = "danger" }
		end)
	end

	local function busy(): boolean
		return form_busy:get()
	end

	local function value_field(secure: boolean): Node
		return ds.TextField {
			value = form_value,
			label = ui.t("settings.providers.env_vars.value"),
			placeholder = function(): string
				return if editing_secret:get() and form_secret:get() then ui.t("settings.providers.env_vars.keep_placeholder"):get() else ""
			end,
			password = secure,
			error = problem(value_error),
			disabled = busy,
			w_full = true,
		}
	end

	local function form_dialog(): Node
		return ds.Dialog {
			open = form_open,
			size = "md",
			hold = busy,
			title = function(): string
				return if editing:get()
					then ui.t("settings.providers.env_vars.edit_title"):get()
					else ui.t("settings.providers.env_vars.add_title"):get()
			end,
			confirm = {
				label = ui.t("common.save"),
				keep_open = true,
				busy = busy,
				disabled = busy,
				on_click = submit,
			},
			ds.TextField {
				value = form_name,
				label = ui.t("settings.providers.env_vars.name"),
				error = problem(name_error),
				autofocus = true,
				disabled = busy,
				w_full = true,
			},
			ui.show(function(): boolean
				return form_secret:get()
			end, function(): Node
				return value_field(true)
			end, function(): Node
				return value_field(false)
			end),
			ds.Settings.Group {
				ds.Settings.Row {
					label = ui.t("settings.providers.env_vars.secret"),
					description = ui.t("settings.providers.env_vars.secret_hint"),
					control = ds.Switch {
						value = form_secret,
						label = ui.t("settings.providers.env_vars.secret"),
						disabled = busy,
					},
				},
			},
		}
	end

	local function remove_dialog(): Node
		return ds.Dialog {
			open = remove_open,
			tone = "danger",
			size = "sm",
			title = function(): string
				return ui.t("settings.providers.env_vars.remove_title", { name = remove_name:get() or "" }):get()
			end,
			body = ui.t("settings.providers.env_vars.remove_body"),
			confirm = {
				label = ui.t("common.remove"),
				on_click = function()
					local name = remove_name:peek()
					if not name then
						return
					end
					props.save({ remove = { name } }):after(function(reply: any)
						if type(reply) == "table" then
							toast.show { title = reply.text, tone = "danger" }
						end
					end, function()
						toast.show { title = ui.t("settings.engine.couldnt_save"):get(), tone = "danger" }
					end)
				end,
			},
		}
	end

	return ds.Settings.Section {
		title = ui.t("settings.providers.env_vars.label"),
		trail = ds.Button {
			ui.t("settings.providers.env_vars.add"),
			tone = "secondary",
			size = "sm",
			on_click = function()
				open_form(nil)
			end,
		},
		ds.Settings.Each(list, function(_v: Variable, _i: number, row: State<Variable>): Node
			return variable_row(row, open_form, open_remove)
		end, {
			wash = true,
			key = function(v: Variable): string
				return v.name
			end,
		}),
		form_dialog(),
		remove_dialog(),
		if props.note then ds.Hint { props.note, px = ds.Settings.inset() } else nil,
	}
end

return M
