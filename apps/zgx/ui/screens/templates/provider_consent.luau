--!strict

local ds = require("@ds")

local M = {}

function M.View(item: any): Node
	local key = item.kind
	if key == "set" and item.secret then
		key = "secret"
	elseif key ~= "unset" and type(item.value) ~= "string" then
		key = `reset_{key}`
	end
	local requester = item.requester
	local source = if not requester then ui.t("settings.providers.consent.cli")
		elseif type(requester.title) == "string" then ui.t("settings.providers.consent.chat", { title = requester.title })
		else ui.t("settings.providers.consent.agent")
	local question = ui.t(`settings.providers.consent.{key}`, {
		provider = item.provider,
		name = item.name,
		value = if item.secret then nil else item.value,
	})
	return ui.column {
		id = "provider-consent",
		w_full = true,
		h_full = true,
		p = "$space.6",
		pt = "$space.7",
		gap = "$space.4",
		ui.scroll {
			grow = 1,
			min_h = 0,
			w_full = true,
			ui.column {
				w_full = true,
				gap = "$space.3",
				ui.row {
					items = "center",
					gap = "$space.2",
					ds.Badge { ui.t("settings.providers.consent.source"), icon = "shield-check" },
					if type(item.device) == "string" then ui.text {
						ui.t("plugins.consent.on_device", { device = item.device }),
						text_size = "$font.size.sm",
						color = "$text.secondary",
						min_w = 0,
						wrap = true,
					} else nil,
				},
				ui.text {
					source,
					literal = true,
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = "$text.secondary",
					wrap = true,
				},
				ui.text {
					question,
					literal = true,
					heading = 1,
					text_size = "$font.size.lg",
					line_height = "$font.line.lg",
					weight = "$font.weight.semibold",
					color = "$text.primary",
					wrap = true,
				},
				ui.text {
					ui.t(if key == "config_dir" then "settings.providers.consent.create" else "settings.providers.runtime.applies"),
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = "$text.secondary",
					wrap = true,
				},
			},
		},
		ui.row {
			w_full = true,
			justify = "end",
			gap = "$space.2",
			ds.Button {
				id = "provider-cancel",
				tone = "secondary",
				size = "md",
				on_click = function()
					ui.invoke("providers.decide", false)
				end,
				ui.t("common.cancel"),
			},
			ds.Button {
				id = "provider-change",
				tone = "primary",
				size = "md",
				on_click = function()
					ui.invoke("providers.decide", true)
				end,
				ui.t("settings.providers.consent.change"),
			},
		},
	}
end

return M
