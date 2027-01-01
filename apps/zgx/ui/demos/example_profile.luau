local ds = require("@ds")
local kit = require("@demos/example_kit")

local name = ui.state("ex_pr_name", "Mara Okafor")
local title = ui.state("ex_pr_title", "Staff engineer")
local zone = ui.state("ex_pr_zone", "lisbon")
local digest = ui.state("ex_pr_digest", true)
local shown = ui.state("ex_pr_state", "ready")
local deleting = ui.state("ex_pr_deleting", false)
local width = ui.state("ex_pr_width", "full")
local function narrow(): boolean
	return width:get() == "narrow"
end
local FULL, NARROW = 900, 560

return {
	id = "ex_profile",
	title = "Profile",
	about = "Personal profile and account settings.",
	demo = function()
		local function name_error(): string?
			return if string.match(name:get(), "%S") then nil else "Enter a name."
		end
		return kit.stage {
			states = {
				{ value = "ready", label = "Ready" },
				{ value = "saving", label = "Saving" },
				{ value = "failed", label = "Failed" },
			},
			state = shown,
			also = ds.Segmented {
				value = width,
				options = { { value = "full", label = "Full window" }, { value = "narrow", label = "Narrow" } },
				label = "Width",
			},
			w = function(): number
				return if narrow() then NARROW else FULL
			end,
			h = 640,
			overlays = {
				ds.Dialog {
					open = deleting,
					title = "Delete your account?",
					body = "You'll be signed out everywhere. This can't be undone.",
					tone = "danger",
					size = "md",
					confirm_text = "mara@halcyon.dev",
					confirm = { label = "Delete account" },
				},
			},
			kit.settings {
				page = "profile",
				ui.presence(narrow, function(is_narrow: boolean): Node
					return ds.Settings.Page {
						title = "Profile",
						description = "Your personal details.",
						ui.show(function()
							return shown:get() == "failed"
						end, ds.Callout { tone = "danger", title = "Couldn't save your profile", body = "Your changes are still here. Check your connection and try again.", action = { label = "Try again", on_click = function() shown:set("ready") end } }),
						ds.Settings.Section {
							ds.Settings.Group {
								ds.Settings.Row {
									label = "Photo",
									description = "Shows beside your chats and comments.",
									lead = ds.Avatar { seed = "mara", size = 40 },
									control = ds.Button { "Change", tone = "secondary", size = "sm" },
								},
								ds.Settings.Row {
									label = "Name",
									stacked = true,
									control = ds.TextField { value = name, name = "Name", w_full = true, error = name_error },
								},
								ds.Settings.Row {
									label = "Title",
									description = "Under your name, wherever it shows.",
									stacked = true,
									control = ds.TextField { value = title, name = "Title", placeholder = "What you do", w_full = true },
								},
								ds.Settings.Row {
									label = "Email",
									description = "mara@halcyon.dev",
									badge = ds.Badge { "Verified", tone = "success", icon = "check-circle" },
									control = ds.Button { "Change", tone = "secondary", size = "sm" },
								},
							},
							ui.row {
								w_full = true,
								justify = "end",
								pt = "$space.2",
								gap = "$space.2",
								ds.Button {
									function()
										return if shown:get() == "saving" then "Saving…" else "Save changes"
									end,
									disabled = function()
										return shown:get() == "saving" or name_error() ~= nil
									end,
								},
							},
						},
						ds.Settings.Section {
							title = "Preferences",
							ds.Settings.Group {
								ds.Settings.Row {
									label = "Time zone",
									description = "Used for quiet hours and your weekly digest.",
									control = ds.Select {
										value = zone,
										name = "Time zone",
										w = 160,
										options = {
											{ value = "lisbon", label = "Lisbon" },
											{ value = "london", label = "London" },
											{ value = "berlin", label = "Berlin" },
											{ value = "nyc", label = "New York" },
										},
									},
								},
								ds.Settings.Row { label = "Weekly digest", description = "What your agents did, on Monday mornings.", control = ds.Switch { value = digest, label = "Weekly digest" } },
							},
						},
						ds.Settings.Section {
							title = "Signed in on",
							ds.Settings.Group {
								ds.Settings.Row { label = "Mara's MacBook Pro", description = "Lisbon · Active now", icon = "laptop", badge = ds.Badge { "This device" } },
								ds.Settings.Row { label = "build-box-02", description = "Frankfurt · 3 hours ago", icon = "remote-server", control = ds.Button { "Sign out", tone = "ghost", size = "sm" } },
							},
						},
						ds.Settings.Section {
							ds.Settings.Group {
								ds.Settings.Row { label = "Delete account", description = "This can't be undone.", danger = true, on_click = function() deleting:set(true) end },
							},
						},
					}
				end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 80 }, mode = "wait" }),
			},
		}
	end,
}
