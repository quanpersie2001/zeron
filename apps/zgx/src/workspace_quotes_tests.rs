use crate::plugins::live;
use std::path::{Path, PathBuf};
use zgx_script::{ScriptHost, Value, testing::TestApp};

// Exercise the shipped overlay, not the similarly named base design-system files.
fn composed(root: &Path) -> PathBuf {
    let target = laid(root, "workspace-rail");
    // Overlay-only tests must not be discovered by the base ui test runner.
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("template-tests/workspace-rail");
    std::fs::create_dir_all(target.join("tests")).unwrap();
    for entry in std::fs::read_dir(tests).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let directory = if name.to_string_lossy().ends_with(".test.luau") {
            target.join("tests")
        } else {
            target.clone()
        };
        std::fs::copy(entry.path(), directory.join(name)).unwrap();
    }
    target
}

fn laid(root: &Path, template: &str) -> PathBuf {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
    let templates = root.join("templates");
    live::sync_zeron(&source, &templates).unwrap();
    live::compose(&templates, template, &Default::default(), false).unwrap();
    let target = templates.join(live::LIVE);
    // Composition intentionally excludes development fixtures and their helpers.
    for entry in std::fs::read_dir(&source).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if entry.path().extension().is_some_and(|ext| ext == "luau") && !target.join(&name).exists()
        {
            std::fs::copy(entry.path(), target.join(name)).unwrap();
        }
    }
    target
}

#[test]
fn workspace_rail_official_overlay_headless_integration() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let report = zgx_script::test_runner::run(&ui, None, |outcome| {
        if let Some(failure) = &outcome.failure {
            eprintln!("{}: {failure}", outcome.name);
        }
    })
    .unwrap();
    // Eighteen capture/render, eight Transcript/side-chat, four model picker and eight overlay tests.
    assert_eq!(report.outcomes.len(), 38, "{report:?}");
    assert_eq!(report.failed(), 0, "{report:?}");
}

#[test]
fn workspace_rail_overlay_tests() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let report = zgx_script::test_runner::run(&ui, Some("workspace rail "), |outcome| {
        if let Some(failure) = &outcome.failure {
            eprintln!("{}: {failure}", outcome.name);
        }
    })
    .unwrap();
    // Two panel sessions, two over settings, two usage-card and two annotation tests.
    assert_eq!(report.outcomes.len(), 8, "{report:?}");
    assert_eq!(report.failed(), 0, "{report:?}");
}

/// What every template Zeron ships must do alike: the default interface's own tests, over each.
#[test]
fn every_official_template_passes_the_shared_feature_tests() {
    const SHARED: [&str; 11] = ["sidebar_kids_shell.test.luau", "hidden_models.test.luau", "child_threads.test.luau", "side_chat_create.test.luau", "side_handoff.test.luau", "lane_close_lifecycle.test.luau", "zeron_commands.test.luau", "branching.test.luau", "command_discovery.test.luau", "history_error.test.luau", "send_error.test.luau"];
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/tests");
    let mut failures = Vec::new();
    for official in crate::plugins::official::OFFICIAL {
        let root = tempfile::tempdir().unwrap();
        let ui = laid(root.path(), official.id);
        std::fs::create_dir_all(ui.join("tests")).unwrap();
        for name in SHARED {
            std::fs::copy(tests.join(name), ui.join("tests").join(name)).unwrap();
        }
        match zgx_script::test_runner::run(&ui, None, |outcome| {
            if let Some(failure) = &outcome.failure {
                failures.push(format!("{}: {}: {failure}", official.id, outcome.name));
            }
        }) {
            Ok(report) => {
                if report.outcomes.is_empty() {
                    failures.push(format!("{}: test runner: no tests ran", official.id));
                }
            }
            Err(error) => failures.push(format!("{}: test runner: {error}", official.id)),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn workspace_quotes_native_read_selection_reports_utf8_segments_and_clear() {
    let mut app = TestApp::new(|runtime| {
        ScriptHost::inline(
            runtime,
            "workspace-native-selection",
            r#"
            local selection = ui.shared("selection", nil)
            local result = ui.state("native_selection_result", nil)
            ui.command { id = "native.read", title = "read", run = function()
                ui.invoke("read_selection", nil)
                result:set(selection:peek())
            end }
            ui.command { id = "native.clear", title = "clear", run = function()
                ui.invoke("clear_selection", nil)
            end }
            return ui.column {
                w_full = true, h_full = true, p = 20, selectable = true,
                ui.text { id = "native-word", w = 40, "café" },
            }
        "#,
        )
    });
    // TestApp owns a Ui only after mounting; install the desktop endpoint then,
    // exactly as main's window setup does, retaining only a weak Ui.
    let selection = app.host.shared("selection", Value::Nil);
    let weak = app.ui.downgrade();
    app.host.action("read_selection", move |_| {
        if let Some(ui) = weak.upgrade() {
            selection.set(crate::selected(&ui));
        }
    });
    let weak = app.ui.downgrade();
    app.host.action("clear_selection", move |_| {
        if let Some(ui) = weak.upgrade() {
            ui.clear_text_selection();
        }
    });
    app.ui.scene.borrow_mut().resize(400., 300.);
    app.frames(5);
    assert_eq!(app.error(), None);
    app.double_click("#native-word");
    assert!(app.host.run_command("native.read"));
    app.frames(2);
    assert_eq!(app.error(), None);
    let result = app
        .host
        .states()
        .into_iter()
        .find(|(name, _)| name == "native_selection_result")
        .unwrap()
        .1;
    assert_eq!(result.field("text"), Some(&Value::from("café")));
    assert_eq!(result.field("same_node"), Some(&Value::Bool(true)));
    assert_eq!(result.field("start_byte"), Some(&Value::Num(0.)));
    assert_eq!(result.field("end_byte"), Some(&Value::Num(5.)));
    let segments = result.field("segments").unwrap().list();
    assert_eq!(segments.len(), 1, "{result:?}");
    assert_eq!(segments[0].field("node_text"), Some(&Value::from("café")));
    assert_eq!(segments[0].field("start_byte"), Some(&Value::Num(0.)));
    assert_eq!(segments[0].field("end_byte"), Some(&Value::Num(5.)));
    assert!(result.field("top").is_some());
    assert!(result.field("bottom").is_some());
    assert!(app.host.run_command("native.clear"));
    assert!(app.host.run_command("native.read"));
    app.frames(2);
    assert!(!app.ui.has_text_selection());
    let result = app
        .host
        .states()
        .into_iter()
        .find(|(name, _)| name == "native_selection_result")
        .unwrap()
        .1;
    assert_eq!(result, Value::Nil);
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_quotes_main_composer_failed_send_retry_restores_raw_draft_and_cargo() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("chat_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(25);
    assert!(app.host.run_command("go_s2"));
    app.frames(25);
    assert_eq!(app.error(), None);

    let draft = app.host.shared("chat.composer.text", Value::Nil);
    let atoms = app.host.shared("chat.composer.atoms", Value::Nil);
    let cargo = app.host.shared("chat.composer.cargo", Value::Nil);
    let quote = Value::record([
        ("id", Value::from("retry-quote")),
        ("kind", Value::from("annotation")),
        ("name", Value::from("[1] Agent")),
        ("who", Value::from("Agent")),
        ("quote", Value::from("quoted passage")),
        ("msg_id", Value::from("retry-message")),
        ("index", Value::Num(1.)),
        ("note", Value::from("saved note")),
    ]);
    atoms.set(Value::List(Vec::new().into()));
    cargo.set(Value::List(vec![quote.clone()].into()));
    draft.set(Value::from("retry raw draft"));
    app.frames(10);
    assert!(app.host.run_command("send_fails"));
    app.click("role:button \"Send message\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    assert_eq!(
        draft.with_untracked(Clone::clone),
        Value::from("retry raw draft")
    );
    assert!(atoms.with_untracked(|value| value.list().is_empty()));
    let recovered = cargo.with_untracked(Clone::clone);
    assert_eq!(
        recovered.list(),
        &[quote],
        "failed send restores quote cargo"
    );

    app.click("role:button \"Send message\"");
    app.frames(30);
    assert_eq!(app.error(), None);
    let calls = app
        .host
        .states()
        .into_iter()
        .find(|(name, _)| name == "calls")
        .unwrap()
        .1;
    let Value::Str(calls) = calls else {
        panic!("expected captured calls")
    };
    let sends: Vec<_> = calls
        .split(',')
        .filter_map(|call| call.strip_prefix("send:s2:"))
        .collect();
    assert_eq!(sends.len(), 2, "{calls}");
    let expected = "retry raw draft\n\nSelected from this conversation:\n- [1] Agent: quoted passage\n  Comment: saved note";
    for sent in sends {
        assert_eq!(
            sent.matches("Selected from this conversation:").count(),
            1,
            "{sent}"
        );
        assert_eq!(sent, expected);
    }
    assert_eq!(draft.with_untracked(Clone::clone), Value::from(""));
    assert!(cargo.with_untracked(|value| value.list().is_empty()));
}

#[test]
fn workspace_quotes_file_cards_batch_flush_survives_caller_unmount() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(
        ui.join("file_cards_unmount_fixture.luau"),
        r#"
        local FileCards = require("@app/screens/chat/file_cards")
        local show_first = ui.state("fc_show_first", true)
        local show_second = ui.state("fc_show_second", false)
        local meta_calls = ui.state("fc_meta_calls", 0)
        local cards = FileCards(function()
            return { id = "fc-chat", cwd = "/tmp/repo", device = "" }
        end)
        ui.command { id = "fc.unmount_first", title = "unmount", run = function()
            show_first:set(false)
        end }
        ui.command { id = "fc.mount_second", title = "mount second", run = function()
            show_second:set(true)
        end }
        local First = ui.component(function(): Node
            local found = cards.find("/tmp/repo/a.txt")
            return ui.text { if found then found.name else "pending-a" }
        end)
        local Second = ui.component(function(): Node
            local found = cards.find("/tmp/repo/b.txt")
            return ui.text { if found then found.name else "pending-b" }
        end)
        return ui.column {
            ui.show(function() return show_first:get() end, function() return First {} end),
            ui.show(function() return show_second:get() end, function() return Second {} end),
        }
        "#,
    )
    .unwrap();
    let seen_paths = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen_for_call = seen_paths.clone();
    let app = TestApp::new(|runtime| {
        let host = ScriptHost::new(runtime, ui.join("file_cards_unmount_fixture.luau"));
        host.async_action("files.metadata", move |arg| {
            let seen_for_call = seen_for_call.clone();
            async move {
                let paths: Vec<String> = arg
                    .field("paths")
                    .map(|v| {
                        v.list()
                            .iter()
                            .filter_map(|p| match p {
                                Value::Str(s) => Some(s.to_string()),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                seen_for_call.lock().unwrap().extend(paths.iter().cloned());
                let entries: Vec<Value> = paths
                    .into_iter()
                    .map(|_| {
                        Value::record([
                            ("kind", Value::from("file")),
                            ("size", Value::Num(12.)),
                        ])
                    })
                    .collect();
                Ok(Value::List(entries.into()))
            }
        });
        host
    });
    app.ui.scene.borrow_mut().resize(600., 400.);
    // Unmount the first caller immediately before its zero-delay flush fires.
    assert!(app.host.run_command("fc.unmount_first"));
    app.frames(5);
    assert_eq!(app.error(), None);
    assert!(app.host.run_command("fc.mount_second"));
    app.frames(10);
    assert_eq!(app.error(), None);
    let paths = seen_paths.lock().unwrap();
    assert!(
        paths.iter().any(|p| p == "b.txt"),
        "subsequent probe must flush after first caller unmounted: {paths:?}"
    );
}

#[test]
fn workspace_rail_double_click_terminal_tab_toggles_full_view() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    // Wrapper fixture that makes the stub terminal's `term:focus()` actually move ZGX focus to the
    // terminal view (matching real `ui.terminal`), which blurs the clicked tab chip between click 1
    // and click 2.
    let entry = ui.join("terminal_dblclick_fixture.luau");
    std::fs::write(
        &entry,
        r#"
local root = require("./shell_fixture")
local tapi = require("@app/screens/panel/terminal_api") :: any
local base_term = tapi.term
local refs: { [string]: any } = {}
tapi.term = function(key: string, options: any?): any
	local s = base_term(key, options)
	if s and not s.__wired_focus then
		s.__wired_focus = true
		s.focus = function()
			local r = refs[key]
			local el = if r then r:peek() else nil
			if el then
				el:focus()
			end
		end
	end
	return s
end
tapi.view = function(props: any): Node
	local r = ui.ref()
	local term = props.term
	local key = nil
	if term then
		for i = 1, 20 do
			local cand = `tab{i}`
			if base_term(cand) == term then
				key = cand
				break
			end
		end
	end
	if key then
		refs[key] = r
	end
	return ui.column {
		ref = r,
		focusable = true,
		grow = 1,
		label = "Terminal",
		ui.text { `terminal {props.label}`, literal = true },
	}
end
return root
"#,
    )
    .unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, entry.clone()));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(30);
    assert_eq!(app.error(), None);

    app.click("#shell-sidebar >> role:button \"Write the docs\"");
    app.frames(20);
    app.click("#titlebar >> role:button \"Panel\"");
    app.wait_until(|a| a.target("#panel-open-terminal").is_ok());
    app.frames(20);
    app.click("#panel-open-terminal");
    app.wait_until(|a| a.target("#panel-strip >> role:tab").is_ok());
    app.frames(20);

    let expanded = |a: &TestApp| {
        a.host
            .states()
            .into_iter()
            .find(|(k, _)| k.ends_with("shell_panel_expanded"))
            .and_then(|(_, v)| v.field("a2").cloned())
            .is_some_and(|v| matches!(v, Value::Bool(true)))
    };
    assert!(!expanded(&app), "starts in split view");

    // Simulate a real human double-click where frames (and ui.after(0) focusers like terminal's term:focus()) run between click 1 and click 2.
    let real_double_click = |a: &mut TestApp, target: &str| {
        let b = a.bounds(target);
        let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
        let button = zgx::input::PointerButton::Primary;
        a.ui.dispatch_with_modifiers(zgx::input::InputEvent::PointerDown { x, y, button }, zgx::input::Modifiers::default());
        a.ui.dispatch_with_modifiers(zgx::input::InputEvent::PointerUp { x, y, button }, zgx::input::Modifiers::default());
        a.frames(3);
        a.ui.dispatch_with_modifiers(zgx::input::InputEvent::PointerDown { x, y, button }, zgx::input::Modifiers::default());
        a.ui.dispatch_with_modifiers(zgx::input::InputEvent::PointerUp { x, y, button }, zgx::input::Modifiers::default());
        a.ui.input.forget_clicks();
        a.frames(20);
    };

    real_double_click(&mut app, "#panel-strip >> role:tab");
    assert!(expanded(&app), "double-clicking terminal tab must expand to full view");
    assert!(
        app.target("#panel-top-strip >> role:tab").is_ok(),
        "top strip must show terminal tab in full view"
    );

    real_double_click(&mut app, "#panel-top-strip >> role:tab");
    assert!(!expanded(&app), "double-clicking top-strip terminal tab must restore split view");
    assert!(
        app.target("#panel-strip >> role:tab").is_ok(),
        "side strip must return after restoring split view"
    );

    // Clicking the tab's close button twice quickly must never promote to full view.
    app.hover("#panel-strip >> role:tab");
    app.frames(10);
    assert!(app.target("#panel-strip >> role:tab >> role:button").is_ok());
    app.double_click("#panel-strip >> role:tab >> role:button");
    app.frames(20);
    assert!(!expanded(&app), "double-clicking close button must not expand to full view");
}

#[test]
fn workspace_rail_side_chat_hides_message_rail_when_narrow() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let entry = ui.join("side_chat_rail_fixture.luau");
    std::fs::write(
        &entry,
        r#"
local root = require("./shell_fixture")
local lanes = require("@app/screens/chat/lanes")
local panel_state = require("@app/screens/panel/state")
local shell_view = require("@app/screens/shell/view")

local side_slot: string? = nil

ui.command {
	id = "fixture.open_side_chat_with_prompts",
	title = "Open side chat",
	run = function()
		local k = panel_state.key("a2", nil)
		if not k then
			return
		end
		panel_state.open(k, "side_chat", {
			chat = "side-rail-chat",
			title = "Side chat",
			data = { parent = "a2" },
		})
		side_slot = panel_state.of(k).active
	end,
}

ui.command {
	id = "fixture.seed_side_chat_prompts",
	title = "Seed two user prompts in side chat",
	run = function()
		if not side_slot then
			return
		end
		local view = lanes.view(side_slot)
		view.session:set({
			id = "side-rail-chat",
			title = "Side chat",
			state = "loaded",
			device = "mac",
			cwd = "/tmp",
		})
		view.messages:set({
			{ id = "u1", role = "user", text = "First prompt" },
			{ id = "a1", role = "assistant", text = "First answer" },
			{ id = "u2", role = "user", text = "Second prompt" },
			{ id = "a2", role = "assistant", text = "Second answer" },
		})
	end,
}

ui.command {
	id = "fixture.toggle_panel_expanded",
	title = "Toggle panel expanded",
	run = function()
		shell_view.toggle_expanded()
	end,
}

return root
"#,
    )
    .unwrap();

    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, entry.clone()));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(30);
    assert_eq!(app.error(), None);

    app.click("#shell-sidebar >> role:button \"Write the docs\"");
    app.frames(20);
    app.click("#titlebar >> role:button \"Panel\"");
    app.frames(20);
    assert!(app.host.run_command("fixture.open_side_chat_with_prompts"));
    app.frames(20);
    assert!(app.host.run_command("fixture.seed_side_chat_prompts"));
    app.frames(30);

    assert!(
        app.target("#message-rail").is_err(),
        "narrow side chat panel must hide the message rail like main chat"
    );

    assert!(app.host.run_command("fixture.toggle_panel_expanded"));
    app.frames(30);
    assert!(
        app.target("#message-rail").is_ok(),
        "wide expanded side chat must show the message rail"
    );

    assert!(app.host.run_command("fixture.toggle_panel_expanded"));
    app.frames(30);
    assert!(
        app.target("#message-rail").is_err(),
        "returning side chat to narrow split width must hide the message rail again"
    );
}

#[test]
fn workspace_rail_annotation_card_stays_in_its_chat_column() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let entry = ui.join("annotation_card_fixture.luau");
    std::fs::write(
        &entry,
        r#"
require("@ds/tokens").setup()
local UserMessage = require("@ds/user_message")
local width = ui.state("annotation_pane_w", 500)
return ui.row {
	w_full = true,
	h_full = true,
	ui.column {
		id = "pane",
		w = function(): number
			return width:get()
		end,
		shrink = 0,
		pt = 400,
		UserMessage {
			id = "m1",
			text = "hi",
			attachments = { { kind = "file", name = "Quote", quote = "A selected passage long enough to wrap over a line or two", comment = "What is this?" } },
		},
	},
	ui.div { id = "next-pane", grow = 1 },
}
"#,
    )
    .unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, entry.clone()));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(10);
    assert_eq!(app.error(), None);

    // A column wider than the card, then one narrower than it: the window has room for the card
    // past both, so only the column keeps it out of the pane beside it.
    for width in [500., 260.] {
        app.host.set_state("annotation_pane_w", Value::Num(width)).unwrap();
        app.hover("#next-pane");
        app.frames(60);
        app.hover("\"1 annotation\"");
        assert!(app.wait_until(|a| a.target("#annotations-card").is_ok()));
        app.frames(30);
        assert_eq!(app.error(), None);
        let (pane, card) = (app.bounds("#pane"), app.bounds("#annotations-card"));
        assert!(card.x >= pane.x - 0.5, "{width}: {card:?} left of {pane:?}");
        assert!(
            card.x + card.width <= pane.x + pane.width + 0.5,
            "{width}: {card:?} past {pane:?}"
        );
    }
}

/// The box a popup's window gives the system's glass and takes the shadow of, as zgx's `panel_of`
/// finds it: through at most four boxes that paint nothing and hold one thing.
fn popup_panel(scene: &zgx::scene::Scene, root: zgx::scene::NodeId) -> zgx::scene::NodeId {
    use zgx::scene::NodeKind;
    let mut panel = scene.children(root)[0];
    for _ in 0..4 {
        let clear = match scene.kind(panel) {
            NodeKind::Container(_) => true,
            NodeKind::Quad(quad) => {
                quad.fill.3 == 0
                    && quad.border_width == 0.
                    && quad.shadows().iter().all(|shadow| shadow.color.3 == 0)
            }
            _ => false,
        };
        match scene.children(panel) {
            [only] if clear => panel = *only,
            _ => break,
        }
    }
    panel
}

/// A plugin that adds at a class makes every element a mount point, each in boxes of its own: the
/// usage card must still be near enough its popup's root to be found, or its window has no glass
/// and the system rims its whole soft shadow.
#[test]
fn workspace_rail_usage_card_is_its_popups_panel_beside_plugins() {
    use crate::plugins::SetPlugins;
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let entry = ui.join("usage_card_fixture.luau");
    let plugin = root.path().join("plugin/init.luau");
    std::fs::create_dir_all(plugin.parent().unwrap()).unwrap();
    std::fs::write(
        &plugin,
        r#"
ui.contribute { target = ".session-title", after = ui.div { w = 4, h = 4 } }
"#,
    )
    .unwrap();
    for plugins in [vec![], vec![crate::plugins::Plugin { name: "badge".into(), entry: plugin }]] {
        let beside = plugins.len();
        let mut app = TestApp::new(|runtime| {
            let host = ScriptHost::new(runtime, entry.clone());
            host.set_plugins(plugins);
            host
        });
        app.ui.scene.borrow_mut().resize(1000., 800.);
        app.ui.set_popup_screens(vec![zgx::scene::Rect::new(0., 0., 1000., 800.)]);
        app.frames(20);
        assert_eq!(app.error(), None);
        app.hover("#workspace-usage-claude-code");
        assert!(app.wait_until(|a| !a.ui.scene.borrow().popups().is_empty()));
        app.frames(40);
        assert_eq!(app.error(), None);
        {
            use zgx::scene::NodeKind;
            let scene = app.ui.scene.borrow();
            let popup = scene.popups()[0];
            let (NodeKind::Quad(quad) | NodeKind::Panel { quad, .. }) = scene.kind(popup_panel(&scene, popup)) else {
                panic!("plugins={beside}: the popup's panel paints nothing");
            };
            assert!(
                quad.shadows().iter().any(|shadow| shadow.color.3 > 0),
                "plugins={beside}: the popup's panel isn't the card"
            );
        }
    }
}

#[test]
fn branch_errors_from_host_promises_keep_their_reason_in_every_template() {
    let state = |app: &TestApp, key: &str| {
        app.host.states().into_iter().find(|(name, _)| name == key).unwrap().1
    };
    for official in crate::plugins::official::OFFICIAL {
        let root = tempfile::tempdir().unwrap();
        let ui = laid(root.path(), official.id);
        for (message, expected) in [
            ("old_host", "Update Zeron on this chat's computer to branch it."),
            ("Engine refused", "Engine refused"),
        ] {
            let mut app = TestApp::new(|runtime| {
                let host = ScriptHost::new(runtime, ui.join("branching_fixture.luau"));
                host.async_action("test.reject_history", move |_| async move { Err(message.to_owned()) });
                host
            });
            app.ui.scene.borrow_mut().resize(1000., 800.);
            app.frames(30);
            assert!(app.host.run_command("host_error"));
            app.hover("\"The finished answer\"");
            app.frames(20);
            app.click("role:button \"More actions\"");
            app.frames(12);
            app.click("role:menuitem \"Branch in new chat\"");
            assert!(app.wait_until(|a| !matches!(state(a, "branch_notice"), Value::Nil)));
            assert_eq!(state(&app, "branch_error_type"), Value::from("userdata"));
            let notice = state(&app, "branch_notice");
            assert_eq!(notice.field("title"), Some(&Value::from("Couldn't branch this chat")));
            assert_eq!(notice.field("body"), Some(&Value::from(expected)), "{}: {message}", official.id);
            assert_eq!(state(&app, "branch_opened"), Value::from("source"));
            assert_eq!(app.error(), None);
        }
    }
}

#[test]
fn side_first_send_errors_from_host_promises_keep_their_reason_in_every_template() {
    for official in crate::plugins::official::OFFICIAL {
        let root = tempfile::tempdir().unwrap();
        let ui = laid(root.path(), official.id);
        let mut app = TestApp::new(|runtime| {
            let host = ScriptHost::new(runtime, ui.join("lanes_fixture.luau"));
            host.async_action("test.reject_history", |_| async { Err("Cannot read the checkpoint".to_owned()) });
            host
        });
        app.ui.scene.borrow_mut().resize(1600., 1100.);
        app.frames(30);
        assert!(app.host.run_command("host_error"));
        app.click("#session-lanes >> role:button \"Side chat\"");
        app.frames(30);
        app.fill(".side-chat-tab >> role:textbox", "keep this side draft");
        app.key(zgx::input::Key::Enter);
        assert!(app.wait_until(|a| a.texts().iter().any(|text| text.contains("Cannot read the checkpoint"))), "{}", official.id);
        assert!(app.text(".side-chat-tab >> role:textbox").contains("keep this side draft"));
        assert_eq!(app.error(), None);
    }
}

/// A file dropped, dragged in from the files pane or pasted shows once, as its card, however it comes:
/// no chip beside it among the words.
#[test]
fn workspace_rail_files_brought_in_show_once() {
    use zgx::input::{InputEvent, PointerButton};
    let root = tempfile::tempdir().unwrap();
    let entry = composed(root.path()).join("chat_fixture.luau");
    let open = |command: &str| {
        let app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, entry.clone()));
        app.ui.scene.borrow_mut().resize(960., 700.);
        app.frames(2);
        assert!(app.host.run_command(command));
        app.frames(30);
        app
    };
    let once = |app: &mut TestApp, how: &str, name: &str| {
        app.frames(10);
        assert_eq!(app.error(), None, "{how}");
        let card = format!("#chat-composer >> role:button ~\"{name}\"");
        assert!(app.find(&card).is_some(), "{how}: no card for {name}");
        let tree = app.tree();
        let field = tree.lines().find(|line| line.contains("textbox \"Message\"")).expect("the composer's field");
        assert!(!field.contains(name), "{how}: {name} is among the words too: {field}");
    };
    let at = |app: &mut TestApp, target: &str, down: f32| {
        let r = app.bounds(target);
        (r.x + r.width / 2., r.y + r.height * down)
    };

    for (command, target, down) in
        [("go_s6", "#transcript", 0.3), ("go_s6", "#chat-composer", 0.5), ("go_home", "#chat-home", 0.15)]
    {
        let mut app = open(command);
        let (x, y) = at(&mut app, target, down);
        let path = PathBuf::from("/tmp/zeron-drop/plan.pdf");
        app.ui.dispatch(InputEvent::FileHover { x, y, path: path.clone() });
        app.frames(2);
        app.ui.dispatch(InputEvent::FilesDrop { x, y, paths: vec![path].into() });
        once(&mut app, &format!("dropped on {target}"), "plan.pdf");
    }

    let mut app = open("go_s6");
    let desktop = app.desktop.clone().expect("a clipboard");
    desktop.copy_files(vec![PathBuf::from("/tmp/zeron-drop/sheet.xlsx")]);
    app.click(r#"role:textbox "Message""#);
    app.frames(5);
    let editor = app.ui.focused_editor().expect("the message box has the keyboard");
    app.ui.paste_into(&editor, None);
    once(&mut app, "pasted", "sheet.xlsx");

    let mut app = open("go_s6");
    let (x, y) = at(&mut app, "#fixture-drag-files", 0.5);
    let (to_x, to_y) = at(&mut app, "#transcript", 0.3);
    let button = PointerButton::Primary;
    app.ui.dispatch(InputEvent::PointerMove { x, y });
    app.ui.dispatch(InputEvent::PointerDown { x, y, button });
    for step in 1..=8u16 {
        let part = f32::from(step) / 8.;
        app.ui.dispatch(InputEvent::PointerMove { x: x + (to_x - x) * part, y: y + (to_y - y) * part });
    }
    app.frames(2);
    app.ui.dispatch(InputEvent::PointerUp { x: to_x, y: to_y, button });
    once(&mut app, "dragged from the files pane", "lib.rs");
}

#[test]
fn workspace_rail_first_send_failure_keeps_the_notice() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let fixture = std::fs::read_to_string(ui.join("chat_fixture.luau")).unwrap()
        .replace("err({ message = \"failed\" })", "ui.after(0, function() err({ message = \"too_large\" }) end)");
    std::fs::write(ui.join("chat_fixture.luau"), fixture).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("chat_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(30);
    assert!(app.host.run_command("go_new_by_hand"));
    app.frames(30);
    let draft = app.host.shared("chat.composer.text", Value::Nil);
    draft.set(Value::from("keep this first draft"));
    app.frames(10);
    assert!(app.host.run_command("send_fails"));
    app.click("role:button \"Send message\"");
    app.frames(40);
    assert_eq!(app.error(), None);
    let notice = app.host.states().into_iter().find(|(n, _)| n == "chat_own_notice" || n.ends_with("::chat_own_notice")).unwrap().1;
    assert_eq!(notice.field("key"), Some(&Value::from("chat.composer.file_too_large")));
}

#[test]
fn workspace_rail_large_images_are_files_in_both_attachment_paths() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("large_image_fixture.luau"), r#"
        local Shared = require("@app/screens/chat/shared")
        local sessions = require("@account/sessions")
        sessions.now:set_key("here", "local")
        sessions.now:set_key("projects", {{id = "audit", name = "Audit", path = "/root", device = "local"}})
        ui.command { id = "attach", title = "attach", run = function()
            Shared.attach_files({{name = "large.png", path = "/large.png", size = 25 * 1024 * 1024}}, "image-chat")
            Shared.attach_files({{name = "small.png", size = 100}}, "image-chat")
            Shared.add_to_chat({"remote.png"}, "/root", "image-chat")
        end }
        return ui.div {}
    "#).unwrap();
    let mut app = TestApp::new(|runtime| {
        let host = ScriptHost::new(runtime, ui.join("large_image_fixture.luau"));
        host.function("chat.image_previewable", |path| Value::Bool(path == Value::from("/large.png")));
        host
    });
    app.frames(5);
    assert!(app.host.run_command("attach"));
    app.frames(5);
    assert_eq!(app.error(), None);
    let drafts = app.host.states().into_iter().find(|(n, _)| n == "chat.composer.drafts");
    assert!(drafts.is_some(), "{:?}", app.host.states());
    let text = format!("{:?}", drafts.unwrap().1);
    assert!(text.contains("large.png") && text.contains("small.png") && text.contains("remote.png"), "{text}");
    assert_eq!(text.matches("Str(\"image\")").count(), 1, "{text}");
}

#[test]
fn workspace_rail_plain_stream_preserves_native_selection_until_annotation() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("lazy_quotes_fixture.luau"), r#"
        require("@ds/tokens").setup()
        require("./cloud_stub")
        local Inline = require("@ds/inline_quotes")
        local registered = ui.state("registered", 0)
        local new = Inline.new
        Inline.new = function(...)
            local own = new(...)
            local register = own.register
            own.register = function(...)
                registered:add(1)
                return register(...)
            end
            return own
        end
        ui.command { id = "copy", title = "Copy", shortcut = "cmd+c", run = function() ui.invoke("copy_selection", nil) end }
        local Shared = require("@app/screens/chat/shared")
        local messages = ui.state("lazy_messages", {{id = "stream", role = "assistant", text = "streaming café passage", streaming = true}})
        local appended = 0
        ui.command {id = "append", title = "append", run = function()
            appended += 1
            messages:set({{id = "stream", role = "assistant", text = `streaming café passage with suffix {appended}`, streaming = true}})
        end}
        return ui.component(function() return require("@ds/transcript").Transcript {
            messages = messages, quote_key = "lazy", name = "lazy",
            on_attach = function(q) Shared.attach_quote(q, "lazy") end,
        } end) {}
    "#).unwrap();
    let mut app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, ui.join("lazy_quotes_fixture.luau")));
    let weak = app.ui.downgrade();
    let desktop = app.desktop.clone().unwrap();
    app.host.action("copy_selection", move |_| {
        if let Some(ui) = weak.upgrade() { desktop.copy(ui.selected_text()); }
    });
    let selection = app.host.shared("selection", Value::Nil);
    let weak = app.ui.downgrade();
    app.host.action("read_selection", move |_| {
        if let Some(ui) = weak.upgrade() { selection.set(crate::selected(&ui)); }
    });
    let weak = app.ui.downgrade();
    app.host.action("clear_selection", move |_| {
        if let Some(ui) = weak.upgrade() { ui.clear_text_selection(); }
    });
    app.ui.scene.borrow_mut().resize(900., 700.);
    app.frames(20);
    let registered = |app: &TestApp| app.host.states().into_iter().find(|(n, _)| n == "registered").unwrap().1;
    assert_eq!(registered(&app), Value::Num(0.));
    let b = app.bounds("\"streaming café passage\"");
    use zgx::input::{InputEvent, PointerButton};
    let (x, y) = (b.x + 1., b.y + 8.);
    app.ui.dispatch(InputEvent::PointerMove { x, y });
    app.ui.dispatch(InputEvent::PointerDown { x, y, button: PointerButton::Primary });
    app.ui.dispatch(InputEvent::PointerMove { x: x + 60., y });
    app.frames(2);
    let copied = app.ui.selected_text();
    assert!(!copied.is_empty());
    app.ui.dispatch(InputEvent::PointerUp { x: x + 60., y, button: PointerButton::Primary });
    std::thread::sleep(std::time::Duration::from_millis(200));
    app.frames(12);
    assert_eq!(app.error(), None);
    assert!(app.find("role:button \"Add to chat\"").is_some(), "{}", app.tree());
    assert_eq!(app.ui.selected_text(), copied, "release must preserve copyable text");
    assert!(app.host.run_command("copy"));
    assert_eq!(app.desktop.as_ref().unwrap().clipboard(), copied);
    assert_eq!(registered(&app), Value::Num(0.), "selection alone must not mount maps");
    assert!(app.host.run_command("append"));
    for _ in 0..3 { std::thread::sleep(std::time::Duration::from_millis(210)); app.frames(4); }
    assert_eq!(app.ui.selected_text(), copied, "words written after it leave the selection alone");
    assert!(app.find("role:button \"Add to chat\"").is_some(), "the action stays while the paragraph grows");
    app.click("role:button \"Add to chat\"");
    app.frames(10);
    assert!(app.find("role:textbox \"Optional comment\"").is_some(), "{}", app.tree());
    assert!(app.host.run_command("append"));
    app.frames(10);
    app.click("role:button \"Add to chat\"");
    app.frames(15);
    assert_eq!(app.error(), None);
    assert!(app.find("role:button \"Comment 1\"").is_some(), "{} cargo: {:?}", app.tree(), app.host.shared("chat.composer.drafts", Value::Nil).with_untracked(Clone::clone));
}

#[test]
fn workspace_rail_command_click_and_command_shift_click_keep_the_open_chat() {
    use zgx::input::{InputEvent, Modifiers, PointerButton};
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("shell_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(30);
    app.click("#sidebar >> role:button \"Ship the release\"");
    app.frames(20);
    let click = |app: &mut TestApp, label: &str, shift: bool| {
        let held = if cfg!(target_os = "macos") { Modifiers { meta: true, shift, ..Modifiers::default() } }
            else { Modifiers { control: true, shift, ..Modifiers::default() } };
        let b = app.bounds(&format!("#sidebar >> role:button \"{label}\""));
        let (x, y) = (b.x + b.width / 2., b.y + b.height / 2.);
        app.ui.dispatch_with_modifiers(InputEvent::PointerMove { x, y }, held);
        app.ui.dispatch_with_modifiers(InputEvent::PointerDown { x, y, button: PointerButton::Primary }, held);
        app.ui.dispatch_with_modifiers(InputEvent::PointerUp { x, y, button: PointerButton::Primary }, held);
        app.ui.input.forget_clicks();
        app.frames(10);
    };
    let marks = |app: &TestApp| app.host.states().into_iter().find(|(n, _)| n.ends_with("::shell_sidebar_marked")).unwrap().1;
    click(&mut app, "Fix the build", false);
    assert_eq!(marks(&app).field("a1"), Some(&Value::Bool(true)));
    assert_eq!(marks(&app).field("b1"), Some(&Value::Bool(true)));
    click(&mut app, "Answer the review", false);
    click(&mut app, "Ship the release", true);
    for id in ["a1", "b1", "b2"] { assert_eq!(marks(&app).field(id), Some(&Value::Bool(true))); }
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_plugin_pages_scroll_without_hiding_account_controls() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("shell_fixture.luau")));
    app.ui.scene.borrow_mut().resize(760., 480.);
    app.frames(25);
    app.host.shared("plugins.pages", Value::Nil).set(Value::List((0..14).map(|i| Value::record([
        ("plugin", Value::from("audit")), ("id", Value::from(format!("page-{i}").as_str())),
        ("title", Value::from(format!("Page {i}").as_str())),
    ])).collect::<Vec<_>>().into()));
    app.frames(30);
    for selector in ["#workspace-home", "#workspace-account", "#workspace-settings", "#workspace-usage-empty"] {
        let b = app.bounds(selector);
        assert!(b.y >= 0. && b.y + b.height <= 480., "{selector}: {b:?}");
    }
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_folded_accounts_have_one_keyboard_trigger() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let fixture = std::fs::read_to_string(ui.join("usage_card_fixture.luau")).unwrap().replace(
        "return ui.column { pt = 300,", r#"
        local usage = {}
        for i = 1, 5 do usage[`account-{i}`] = {{active = true, windows = {{label = "Session", used = i / 10}}}} end
        agents.on_device:set({ [""] = usage })
        return ui.column { pt = 300,"#);
    std::fs::write(ui.join("usage_card_fixture.luau"), fixture).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("usage_card_fixture.luau")));
    app.ui.scene.borrow_mut().resize(900., 700.);
    app.frames(25);
    app.key(zgx::input::Key::Tab);
    assert_eq!(app.ui.input.focused(), app.target("#workspace-usage-deck").ok(), "{}", app.tree());
    app.key(zgx::input::Key::Enter);
    app.frames(20);
    assert!(app.find("#workspace-usage-deck").is_none(), "{}", app.tree());
    app.key(zgx::input::Key::Tab);
    app.key(zgx::input::Key::Escape);
    app.frames(15);
    assert_eq!(app.ui.input.focused(), app.target("#workspace-usage-deck").ok(), "{}", app.tree());
    app.key(zgx::input::Key::Space);
    app.frames(20);
    assert!(app.find("#workspace-usage-deck").is_none());
    assert!(app.ui.input.focused().is_some(), "Space opening focuses a cell");
    app.key(zgx::input::Key::Escape);
    app.frames(15);
    assert_eq!(app.ui.input.focused(), app.target("#workspace-usage-deck").ok());
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_account_data_and_mouse_open_never_take_focus() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let fixture = std::fs::read_to_string(ui.join("usage_card_fixture.luau")).unwrap().replace(
        "return ui.column { pt = 300,", r#"
        local usage = {}
        for i = 1, 5 do usage[`account-{i}`] = {{active = true, windows = {{label = "Session", used = i / 10}}}} end
        agents.on_device:set({ [""] = usage })
        ui.command { id = "fewer", title = "fewer", run = function()
            usage["account-4"], usage["account-5"] = nil, nil
            agents.on_device:set({ [""] = usage })
        end }
        return ui.column { pt = 300,"#);
    std::fs::write(ui.join("usage_card_fixture.luau"), fixture).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("usage_card_fixture.luau")));
    app.ui.scene.borrow_mut().resize(900., 700.);
    app.frames(25);
    app.click("#workspace-usage-deck");
    let focused = app.ui.input.focused();
    app.frames(20);
    assert_eq!(app.ui.input.focused(), focused, "mouse open must not focus a cell");
    assert!(app.host.run_command("fewer"));
    app.frames(20);
    assert_eq!(app.ui.input.focused(), focused, "data must not focus a cell");
    assert_eq!(app.error(), None);
    let app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("usage_card_fixture.luau")));
    app.ui.scene.borrow_mut().resize(900., 700.);
    app.frames(25);
    assert!(app.host.run_command("fewer"));
    app.frames(20);
    assert!(app.ui.input.focused().is_none(), "data-only unfolding must not take focus");
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_message_navigation_opens_by_keyboard_without_hover_focus_theft() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("chat_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(30);
    assert!(app.host.run_command("go_s1"));
    app.frames(30);
    let trigger = app.target("#message-rail-ticks").unwrap();
    assert!(app.ui.input.focus(&app.ui.scene, Some(trigger)));
    app.key(zgx::input::Key::Enter);
    app.frames(12);
    assert_eq!(app.ui.input.focused(), app.target("#message-rail-list").ok(), "{}", app.tree());
    std::thread::sleep(std::time::Duration::from_millis(250));
    app.frames(4);
    assert_eq!(app.ui.input.focused(), app.target("#message-rail-list").ok());
    app.key(zgx::input::Key::Tab);
    for _ in 0..80 {
        app.frames(2);
        if app.find("#message-rail-list").is_none() { break; }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.find("#message-rail-list").is_none(), "Tab out closes a purely keyboard-open list");
    assert!(app.ui.input.focus(&app.ui.scene, Some(trigger)));
    app.key(zgx::input::Key::Enter);
    app.frames(12);
    app.key(zgx::input::Key::Escape);
    app.frames(10);
    assert_eq!(app.ui.input.focused(), Some(trigger));
    app.hover("#message-rail-ticks");
    app.frames(12);
    app.hover("#message-rail-list");
    app.frames(10);
    assert_eq!(app.ui.input.focused(), Some(trigger), "hover must not move keyboard focus");
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_csv_uses_shared_table_rows_and_keeps_both_scroll_axes() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("csv_audit_fixture.luau"), r#"
        require("@ds/tokens").setup()
        local CsvTable = require("@ds/csv_table")
        return ui.component(function() return CsvTable {
            text = function()
                local rows = {"Name,A descriptive header that must wrap across several lines without truncating its words"}
                for i = 1, 100 do table.insert(rows, `Row{i},Value {i}`) end
                return table.concat(rows, "\n")
            end,
            on_bad = function() error("valid csv") end,
        } end) {}
    "#).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("csv_audit_fixture.luau")));
    app.ui.scene.borrow_mut().resize(240., 180.);
    app.frames(20);
    assert_eq!(app.error(), None);
    assert!(app.find(".data-table-head").is_some(), "{}", app.tree());
    assert!(app.bounds("\"A descriptive header that must wrap across several lines without truncating its words\"").height > 28.);
    assert!(app.find("\"Row1\"").is_some());
    app.scroll("#csv-rows", 4000.);
    app.frames(12);
    assert!(app.find("\"Row100\"").is_some(), "{}", app.tree());
    let x = app.bounds("\"Name\"").x;
    let scroller = app.target("#csv-columns").unwrap();
    zgx_script::driver::wheel(&mut app.ui, scroller, 300., 0., None);
    app.frames(12);
    assert!(app.bounds("\"Name\"").x < x);
}

#[test]
fn workspace_rail_message_actions_can_be_opened_without_hovering() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let mut app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, ui.join("branching_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1000., 800.);
    app.frames(30);
    let more = app.target(".message-actions >> role:button \"More actions\"").unwrap();
    let actions = app.target(".message-actions").unwrap();
    app.hover(".message-actions");
    app.frames(5);
    app.click(".message-actions >> role:button \"Copy message\"");
    app.ui.dispatch(zgx::input::InputEvent::PointerMove {x: 0., y: 0.});
    app.frames(10);
    assert_eq!(app.ui.scene.borrow().effects(actions).opacity, 0., "mouse clicks must not pin the action strip open");
    for _ in 0..100 {
        if app.ui.input.focused() == Some(more) { break; }
        app.key(zgx::input::Key::Tab);
    }
    assert_eq!(app.ui.input.focused(), Some(more), "actions must be reachable by Tab");
    app.frames(10);
    app.key(zgx::input::Key::Enter);
    app.frames(15);
    assert!(app.find("role:menuitem \"Branch in new chat\"").is_some(), "{}", app.tree());
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_full_view_reveals_the_selected_tab_in_both_directions() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("tab_scroll_audit_fixture.luau"), r#"
        local root = require("./shell_fixture")
        local panel = require("@app/screens/panel/state")
        local view = require("@app/screens/shell/view")
        local ids = {}
        ui.command { id = "audit.tabs", title = "tabs", run = function()
            local key = panel.key("a2", nil)
            for i = 1, 20 do ids[i] = panel.open(key, "terminal", {title = `Terminal {i}`}) end
            view.set_files(true)
            view.toggle_expanded()
        end }
        ui.command { id = "audit.first", title = "first", run = function() panel.activate(panel.key("a2", nil), ids[1], false) end }
        ui.command { id = "audit.last", title = "last", run = function() panel.activate(panel.key("a2", nil), ids[20], false) end }
        return root
    "#).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("tab_scroll_audit_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1000., 800.);
    app.frames(30);
    app.click("#shell-sidebar >> role:button \"Write the docs\"");
    app.frames(20);
    assert!(app.host.run_command("audit.tabs"));
    app.frames(60);
    for (command, title) in [("audit.first", "Terminal 1"), ("audit.last", "Terminal 20")] {
        assert!(app.host.run_command(command));
        app.frames(30);
        let strip = app.bounds("#panel-top-strip");
        let tab = app.bounds(&format!("#panel-top-strip >> role:tab \"{title}\""));
        assert!(tab.x >= strip.x - 1. && tab.x + tab.width <= strip.x + strip.width + 1., "{title}: {tab:?}, strip {strip:?}");
    }
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_cold_account_controls_seed_a_complete_catalog() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("cold_catalog_fixture.luau"), r#"
        require("@app/screens/shell/workspace_account")
        local catalog = require("@app/screens/chat/store").catalog:peek()
        assert(type(catalog.models) == "table", "cold account controls must not preempt the chat catalog schema")
        assert(type(catalog.harnesses) == "table" and catalog.state == "looking")
        return ui.div {}
    "#).unwrap();
    let app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("cold_catalog_fixture.luau")));
    app.frames(5);
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_metadata_budget_does_not_cycle_after_512_paths() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("metadata_budget_fixture.luau"), r#"
        local cards = require("@app/screens/chat/file_cards")(function()
            return { id = "budget", cwd = "/root" }
        end)
        return ui.component(function()
            ui.effect(function()
                for i = 1, 513 do cards.find(`/root/{i}.txt`) end
            end)
            return ui.div {}
        end) {}
    "#).unwrap();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = calls.clone();
    let app = TestApp::new(|runtime| {
        let host = ScriptHost::new(runtime, ui.join("metadata_budget_fixture.luau"));
        host.async_action("files.metadata", move |arg| {
            seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let entries = arg.field("paths").unwrap().list().iter().map(|_| Value::record([
                ("kind", Value::from("file")), ("size", Value::Num(1.)),
            ])).collect::<Vec<_>>();
            async move { Ok(Value::List(entries.into())) }
        });
        host
    });
    app.frames(20);
    let before = calls.load(std::sync::atomic::Ordering::Relaxed);
    app.frames(30);
    assert_eq!(app.error(), None);
    assert!(before > 0);
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), before);
}

#[test]
fn workspace_rail_csv_header_remeasures_when_same_column_count_changes() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("csv_reflow_fixture.luau"), r#"
        require("@ds/tokens").setup()
        local text = ui.state("csv_text", "A,B\n1,2")
        ui.command { id = "long", title = "long", run = function()
            text:set("A,A very long descriptive header with many wide WWW words repeated many times so that it wraps across several lines\n1,2")
        end }
        return ui.component(function() return require("@ds/csv_table") {
            text = function() return text:get() end, on_bad = function() error("valid csv") end,
        } end) {}
    "#).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("csv_reflow_fixture.luau")));
    app.ui.scene.borrow_mut().resize(400., 300.);
    app.frames(10);
    let before = app.bounds(".data-table-head").height;
    app.host.run_command("long");
    app.frames(12);
    assert_eq!(app.error(), None);
    assert!(app.bounds(".data-table-head").height > before, "{}", app.tree());
}

#[test]
fn shared_cd_lookup_is_bounded_on_a_long_chat() {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    if let Ok(source) = std::env::var("ROUND2_AGENT_SOURCE") {
        std::fs::copy(source, ui.join("screens/chat/links/agent.luau")).unwrap();
    }
    std::fs::write(ui.join("cd_budget_fixture.luau"), r#"
        local Agent = require("@app/screens/chat/links/agent")
        local messages = {}
        for i = 1, 1051 do
            table.insert(messages, {id = tostring(i), role = "assistant", runs = {{sum = "stable"}}})
        end
        local output = ui.state("cd_output", {})
        ui.command { id = "lookup", title = "lookup", run = function()
            local first = Agent.cmds("long", messages, "1050")
            local next = Agent.cmds("long", messages, "1051")
            output:set({#first, #next, first[#first], next[#next]})
        end }
        return ui.div {}
    "#).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let app = TestApp::new(|runtime| {
        let host = ScriptHost::new(runtime, ui.join("cd_budget_fixture.luau"));
        host.function("chat.reply_blocks", move |id| {
            seen.fetch_add(1, Ordering::Relaxed);
            let Value::Str(id) = id else { return Value::Nil };
            let tools = (0..30).map(|_| Value::record([
                ("kind", Value::from("exec")), ("verb", Value::from("Ran")),
                ("call", Value::from(format!("cd /root/{} && test", id.as_ref()).as_str())),
            ])).collect::<Vec<_>>();
            Value::List(vec![Value::record([("tools", Value::List(tools.into()))])].into())
        });
        host
    });
    app.frames(3);
    let began = std::time::Instant::now();
    assert!(app.host.run_command("lookup"));
    let elapsed = began.elapsed().as_secs_f64() * 1000.;
    app.frames(3);
    assert_eq!(app.error(), None);
    let count = calls.load(Ordering::Relaxed);
    println!("cd lookup: 1051 replies, two adjacent lookups, {count} block fetches, {elapsed:.3} ms");
    assert!(count <= 4, "{count} fetches");
    let output = app.host.states().into_iter().find(|(n, _)| n == "cd_output").unwrap().1;
    assert_eq!(output.list()[0], Value::Num(64.));
    assert_eq!(output.list()[1], Value::Num(64.));
    assert_eq!(output.list()[2], Value::from("cd /root/1050 && test"));
    assert_eq!(output.list()[3], Value::from("cd /root/1051 && test"));
}

#[test]
fn workspace_rail_file_preview_shrinks_before_unmounting() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("file_close_fixture.luau"), r#"
        require("@ds").setup()
        local body = string.rep("A line of the file.\n", 12)
        local files = {
            find = function(t) return {path = t, name = "a.txt", size = #body} end,
            check = function() end, here = function() return true end,
            read = function() return {after = function(_, ok) ok({text = body, size = #body}) end} end,
        }
        return ui.column { id = "card", w = 600,
            require("@ds/file_card").Row {items = {{target = "/tmp/a.txt", words = "a.txt"}}, files = files},
        }
    "#).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("file_close_fixture.luau")));
    app.ui.scene.borrow_mut().resize(700., 600.);
    app.frames(12);
    let closed = app.bounds("#card").height;
    app.click("role:button \"a.txt\"");
    app.frames(5);
    std::thread::sleep(std::time::Duration::from_millis(500));
    app.frames(10);
    let opened = app.bounds("#card").height;
    assert!(opened > closed + 30.);
    app.click("role:button \"a.txt\"");
    app.frames(2);
    std::thread::sleep(std::time::Duration::from_millis(30));
    app.frames(2);
    let closing = app.bounds("#card").height;
    assert!(closing > closed + 5., "preview must remain in flow during closing: {closed} -> {opened} -> {closing}");
    std::thread::sleep(std::time::Duration::from_millis(500));
    app.frames(10);
    assert!((app.bounds("#card").height - closed).abs() < 1.);
    assert_eq!(app.error(), None);
}

#[test]
fn workspace_rail_quote_pin_uses_rewrapped_byte_range_not_text_fraction() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("pin_reflow_fixture.luau"), r#"
        require("@ds").setup()
        local Inline = require("@ds/inline_quotes")
        local Shared = require("@app/screens/chat/shared")
        local prefix = string.rep("short line\n", 10)
        local text = prefix .. string.rep("a long final line of words ", 80)
        return ui.component(function()
            local quotes = Inline.new(function() return "pin-reflow" end, function() end)
            quotes.select({"m"})
            local register = quotes.register
            quotes.register = function(...)
                local node = register(...)
                ui.after(0, function()
                    Shared.attach_quote({text = prefix, who = "Agent", msg_id = "m", byte_range = {
                        msg_id = "m", node_text = node.text, start_byte = 0, end_byte = #prefix - 1,
                        end_x = 70, end_y = 216, end_w = 600,
                    }}, "pin-reflow")
                end)
                return node
            end
            return ui.column { w_full = true, provide = {inline_quotes = quotes, message = "m"},
                require("@ds/markdown") {text = text, breaks = true},
            }
        end) {}
    "#).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("pin_reflow_fixture.luau")));
    let weak = app.ui.downgrade();
    app.host.function("text_range_end", move |request| {
        weak.upgrade().map_or(Value::Nil, |ui| crate::text_range_end(&ui, &request))
    });
    app.ui.scene.borrow_mut().resize(600., 1600.);
    app.frames(15);
    assert_eq!(app.error(), None);
    let y = app.bounds("role:button \"Comment 1\"").y;
    app.ui.scene.borrow_mut().resize(300., 1600.);
    app.frames(15);
    let after = app.bounds("role:button \"Comment 1\"").y;
    assert!((after - y).abs() < 5., "short lines do not rewrap: pin {y} -> {after}");
}

#[test]
fn shared_late_host_file_never_reveals_the_new_chats_panel() {
    for rail in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let ui = if rail { composed(root.path()) } else { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui") };
        // Keep module aliases rooted at the shipped UI, as an app's fixture is.
        let fixture = ui.join("shell_fixture.luau");
        let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, fixture));
        app.ui.scene.borrow_mut().resize(1200., 800.);
        app.frames(25);
        app.click("#sidebar >> role:button \"Write the docs\"");
        app.frames(15);
        app.click("#sidebar >> role:button \"Ship the release\"");
        app.frames(15);
        assert!(app.host.run_command("late_host_file"));
        app.frames(10);
        assert_eq!(app.error(), None);
    }
}

#[test]
fn workspace_rail_chips_and_unlit_annotated_code_keep_their_own_wash() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("quote_wash_fixture.luau"), r#"
        require("@ds").setup()
        local text = "Keep inline code and src/a.rs"
        local Shared = require("@app/screens/chat/shared")
        Shared.attach_quote({text = "inline code", who = "Agent", msg_id = "m", byte_range = {
            msg_id = "m", node_text = text, start_byte = 5, end_byte = 16,
        }}, "wash")
        return ui.component(function()
            local quotes = require("@ds/inline_quotes").new(function() return "wash" end, function() end, nil, function() return false end)
            return ui.column { w_full = true, provide = {inline_quotes = quotes, message = "m"},
                require("@ds/markdown") {text = "Keep `inline code` and [src/a.rs](zeron-file:src/a.rs)"},
            }
        end) {}
    "#).unwrap();
    let app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("quote_wash_fixture.luau")));
    app.ui.scene.borrow_mut().resize(800., 600.);
    app.frames(15);
    assert_eq!(app.error(), None);
    let scene = app.ui.scene.borrow();
    let mut checked_code = false;
    let mut checked_chip = false;
    for (node, _) in app.ui.semantics.borrow().iter() {
        if let zgx::scene::NodeKind::RichText { text } = scene.kind(node) {
            for run in text.runs() {
                let shown = &text.text()[run.range.clone()];
                if shown.contains("inline code") || shown.contains("src/a.rs") {
                    assert!(run.background.is_some_and(|color| color.3 > 0), "{shown}: {:?}", run.background);
                    checked_code |= shown.contains("inline code");
                    checked_chip |= shown.contains("src/a.rs");
                }
            }
        }
    }
    assert!(checked_code && checked_chip);
}

#[test]
fn shared_unchanged_link_result_keeps_the_paragraph_node() {
    for rail in [false, true] {
    let root = tempfile::tempdir().unwrap();
    let ui = if rail { composed(root.path()) } else { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui") };
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("chat_fixture.luau")));
    app.ui.scene.borrow_mut().resize(900., 760.);
    for command in ["go_s2", "nav_turn", "nav_end"] {
        assert!(app.host.run_command(command));
        app.frames(30);
    }
    let before = app.target("#transcript >> role:link \"src/parse.rs:12\"").unwrap();
    app.host.shared("files.events", Value::Nil).set(Value::record([("here:/work/atlas", Value::Num(10.))]));
    app.frames(30);
    assert_eq!(app.error(), None);
    assert_eq!(app.target("#transcript >> role:link \"src/parse.rs:12\"").unwrap(), before);
    }
}

#[test]
fn workspace_rail_unmounted_tab_width_is_zero_in_both_strips() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    std::fs::write(ui.join("unmeasured_tab_fixture.luau"), r#"
        local Strip = require("@ds/tab_strip")
        local new = Strip.new
        local seen = ui.state("unmeasured_strips", {})
        Strip.new = function(props)
            if props.key == "panel_tab" or props.key == "panel_top_tab" then
                assert(props.width("not-mounted") == 0, "unmeasured tabs must report zero")
                seen:set_key(props.key, true)
            end
            return new(props)
        end
        local shell = require("./shell_fixture")
        ui.command {id = "unmounted.full", title = "Full panel", run = function()
            local state = require("@app/screens/panel/state")
            state.open(state.key("a2", nil), "terminal", {title = "Terminal"})
            local view = require("@app/screens/shell/view")
            view.set_files(true)
            view.toggle_expanded()
        end}
        return shell
    "#).unwrap();
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("unmeasured_tab_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(25);
    app.click("#shell-sidebar >> role:button \"Write the docs\"");
    app.frames(15);
    assert!(app.host.run_command("unmounted.full"));
    app.frames(15);
    assert_eq!(app.error(), None);
    let seen = app.host.states().into_iter().find(|(name, _)| name == "unmeasured_strips").unwrap().1;
    assert_eq!(seen.field("panel_tab"), Some(&Value::Bool(true)), "{seen:?}");
    assert_eq!(seen.field("panel_top_tab"), Some(&Value::Bool(true)), "{seen:?}");
}

#[test]
fn shared_v2_child_disclosure_is_visible_on_keyboard_focus() {
    let root = tempfile::tempdir().unwrap();
    let ui = laid(root.path(), "zeron-v2");
    let mut app = TestApp::new(|runtime| ScriptHost::new(runtime, ui.join("shell_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1200., 800.);
    app.frames(25);
    assert!(app.host.run_command("delegate_build"));
    app.frames(15);
    let chevron = app.target("role:button \"Fold child chats\"")
        .or_else(|_| app.target("role:button \"Unfold child chats\"")).unwrap();
    for _ in 0..200 {
        if app.ui.input.focused() == Some(chevron) { break; }
        app.key(zgx::input::Key::Tab);
    }
    assert_eq!(app.ui.input.focused(), Some(chevron));
    for _ in 0..40 {
        app.frames(2);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(app.ui.scene.borrow().effects(chevron).opacity > 0.9);
    assert_eq!(app.error(), None);
}

#[test]
fn shared_localhost_markdown_source_routing_works_in_both_templates() {
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui/tests/lane_links.test.luau");
    for template in ["zeron-v2", "workspace-rail"] {
        let root = tempfile::tempdir().unwrap();
        let ui = laid(root.path(), template);
        std::fs::create_dir_all(ui.join("tests")).unwrap();
        std::fs::copy(&tests, ui.join("tests/lane_links.test.luau")).unwrap();
        let report = zgx_script::test_runner::run(&ui, Some("localhost in side"), |_| {}).unwrap();
        assert_eq!(report.outcomes.len(), 1);
        assert_eq!(report.failed(), 0, "{template}: {report:?}");
    }
}

#[test]
fn workspace_rail_wide_messages_share_the_composer_centre() {
    let root = tempfile::tempdir().unwrap();
    let ui = composed(root.path());
    let mut app = TestApp::new(|rt| ScriptHost::new(rt, ui.join("chat_fixture.luau")));
    app.ui.scene.borrow_mut().resize(1400., 800.);
    app.frames(30);
    app.host.run_command("bench.long");
    app.frames(40);
    assert_eq!(app.error(), None);
    let textbox = app.target("role:textbox").unwrap();
    let scene = app.ui.scene.borrow();
    let mut composer_node = textbox;
    while scene.bounds(composer_node).width < 684. { composer_node = scene.parent(composer_node).unwrap(); }
    let composer = scene.bounds(composer_node);
    let articles: Vec<_> = app.ui.semantics.borrow().iter()
        .filter(|(_, m)| format!("{:?}", m.role) == "Article")
        .map(|(n, _)| scene.bounds(n)).collect();
    assert!(!articles.is_empty());
    for b in articles {
        assert!((b.x + b.width / 2. - composer.x - composer.width / 2.).abs() < 2., "message {b:?}, composer {composer:?}");
    }
}

mod round3 {
    use super::*;
    use zgx::input::{InputEvent, PointerButton, Key};
    fn wait(app: &mut TestApp) {
        for _ in 0..20 { app.frame(); std::thread::sleep(std::time::Duration::from_millis(16)); }
    }
    fn drag(app: &mut TestApp, a: (f32, f32), b: (f32, f32)) {
        app.ui.dispatch(InputEvent::PointerMove { x: a.0, y: a.1 });
        app.ui.dispatch(InputEvent::PointerDown { x: a.0, y: a.1, button: PointerButton::Primary });
        for i in 1..=4 {
            let f = i as f32 / 4.;
            app.ui.dispatch(InputEvent::PointerMove { x: a.0 + (b.0-a.0)*f, y: a.1 + (b.1-a.1)*f });
            app.frame();
        }
        app.ui.dispatch(InputEvent::PointerUp { x: b.0, y: b.1, button: PointerButton::Primary });
        wait(app);
    }
    fn open(ui: &Path, text: &str) -> TestApp {
        std::fs::write(ui.join("round3_fixture.luau"), format!(r#"
            require("@ds").setup()
            require("./cloud_stub")
            local Shared = require("@app/screens/chat/shared")
            local got = ui.state("round3_got", {{}})
            return ui.component(function() return require("@ds/transcript").Transcript {{
                messages = ui.use_state({{{{id = "a1", role = "assistant", model = "Agent", copy = "x", at = "10:01", text = {text:?}}},
                    {{id = "u2", role = "user", text = "Followup plain message", at = "10:02"}}}}),
                quote_key = "round3",
                on_attach = function(q) got:set(q) Shared.attach_quote(q, "round3") end,
                on_side_chat = function(q) got:set(q) end,
            }} end) {{}}
        "#)).unwrap();
        let mut app = TestApp::with_desktop(|rt| ScriptHost::new(rt, ui.join("round3_fixture.luau")));
        let selection = app.host.shared("selection", Value::Nil);
        let weak = app.ui.downgrade();
        app.host.action("read_selection", move |_| { if let Some(ui) = weak.upgrade() { selection.set(crate::selected(&ui)); } });
        let weak = app.ui.downgrade();
        app.host.action("clear_selection", move |_| { if let Some(ui) = weak.upgrade() { ui.clear_text_selection(); } });
        let weak = app.ui.downgrade();
        app.host.function("text_range_end", move |r| weak.upgrade().map_or(Value::Nil, |ui| crate::text_range_end(&ui, &r)));
        app.ui.scene.borrow_mut().resize(1000., 900.);
        wait(&mut app);
        app
    }
    fn got(app: &TestApp) -> Value { app.host.states().into_iter().find(|(n, _)| n == "round3_got").unwrap().1 }
    fn texts(app: &TestApp, prefix: &str) -> Vec<zgx::scene::Rect> {
        let scene = app.ui.scene.borrow();
        let mut out: Vec<_> = app.ui.semantics.borrow().iter().filter(|(n, _)| match scene.kind(*n) {
            zgx::scene::NodeKind::Text { text, .. } => text.starts_with(prefix),
            zgx::scene::NodeKind::RichText { text } => text.text().starts_with(prefix), _ => false,
        }).map(|(n, _)| scene.bounds(n)).collect();
        out.sort_by(|a,b| a.y.partial_cmp(&b.y).unwrap()); out
    }
    #[test]
    fn workspace_rail_first_quote_waits_for_layout_and_pins_the_selected_paragraph() {
        for text in ["Same paragraph here.\n\nSame paragraph here.", "Last paragraph above.\n\nLast paragraph here.", "```lua\nlocal code = 1\n```\n\nLast paragraph here."] {
            let root = tempfile::tempdir().unwrap();
            let ui = composed(root.path());
            let mut app = open(&ui, text);
            let end = *texts(&app, if text.starts_with("Same") {"Same"} else {"Last"}).last().unwrap();
            let start = if text.starts_with("```") { texts(&app, "local code")[0] } else { end };
            drag(&mut app, (start.x+2., start.y+10.), (end.x+90., end.y+10.));
            let selected = app.ui.selected_text();
            assert!(!selected.is_empty());
            app.click("role:button \"Add to chat\""); wait(&mut app);
            let field = app.bounds("role:textbox \"Optional comment\"");
            assert!((field.y-end.y).abs() < 100., "field {field:?}, selection {end:?}");
            app.key(Key::Enter); wait(&mut app);
            assert_eq!(app.error(), None);
            let q = got(&app);
            assert_eq!(q.field("text"), Some(&Value::Str(selected.into())));
            let pin = app.bounds("role:button \"Comment 1\"");
            let current = *texts(&app, if text.starts_with("Same") {"Same"} else {"Last"}).last().unwrap();
            assert!((pin.y - current.y + 12.).abs() < 5., "pin {pin:?}, selected paragraph {current:?}; {q:?}");
            if text.starts_with("```") { assert_eq!(q.field("segments").unwrap().list().len(), 2); }
        }
    }
    #[test]
    fn workspace_rail_a_comment_opens_beside_an_empty_table_cell() {
        let root = tempfile::tempdir().unwrap();
        let ui = composed(root.path());
        let mut app = open(&ui, "Last paragraph here.\n\n| Name | Note |\n| --- | --- |\n| One |  |\n");
        let at = texts(&app, "Last")[0];
        drag(&mut app, (at.x+2., at.y+10.), (at.x+90., at.y+10.));
        app.click("role:button \"Add to chat\""); wait(&mut app);
        assert!(app.find("role:textbox \"Optional comment\"").is_some(), "{}", app.tree());
        app.key(Key::Enter); wait(&mut app);
        assert!(app.find("role:button \"Comment 1\"").is_some());
        assert_eq!(app.error(), None);
    }

    #[test]
    fn workspace_rail_two_pins_apart_in_one_line_each_stay_at_their_words() {
        let root = tempfile::tempdir().unwrap();
        let ui = composed(root.path());
        let mut app = open(&ui, "Last paragraph here.");
        for (from, to) in [(2., 50.), (84., 136.)] {
            let at = texts(&app, "Last")[0];
            drag(&mut app, (at.x+from, at.y+10.), (at.x+to, at.y+10.));
            app.click("role:button \"Add to chat\""); wait(&mut app);
            app.key(Key::Enter); wait(&mut app);
        }
        let (one, two) = (app.bounds("role:button \"Comment 1\""), app.bounds("role:button \"Comment 2\""));
        assert!((two.x - one.x - 86.).abs() < 12., "one {one:?}, two {two:?}");
        assert_eq!(app.error(), None);
    }

    #[test]
    fn workspace_rail_partial_maps_keep_both_real_selection_endpoints() {
        for reverse in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let ui = composed(root.path());
            let mut app = open(&ui, "Answer plain message");
            let a = texts(&app, "Followup")[0];
            drag(&mut app, (a.x+2., a.y+10.), (a.x+60., a.y+10.));
            app.click("role:button \"Add to chat\""); wait(&mut app);
            app.key(Key::Enter); wait(&mut app);
            let a = texts(&app, "Answer")[0];
            let b = texts(&app, "Followup")[0];
            let (a,b) = ((a.x+30., a.y+10.), (b.x+140., b.y+10.));
            if reverse { drag(&mut app, b, a); } else { drag(&mut app, a, b); }
            assert!(app.find("role:button \"Ask in side chat\"").is_some(), "selected {:?}; {}", app.ui.selected_text(), app.tree());
            app.click("role:button \"Ask in side chat\""); wait(&mut app);
            let q = got(&app);
            assert_eq!(q.field("msg_id"), Some(&Value::Str("a1".into())), "{q:?}");
            assert_eq!(q.field("who"), Some(&Value::Str("Agent and You".into())), "{q:?}");
            assert_eq!(q.field("from"), None, "{q:?}");
            assert_eq!(app.error(), None);
        }
    }

    #[test]
    fn shared_message_actions_fade_in_with_zeron_motion() {
        for template in ["zeron", "workspace-rail"] {
            let root = tempfile::tempdir().unwrap();
            let ui = laid(root.path(), template);
            let mut app = open(&ui, "Answer plain message");
            let a = texts(&app, "Answer")[0];
            app.ui.dispatch(InputEvent::PointerMove { x: a.x+20., y: a.y+5. });
            let mut intermediate = false;
            for _ in 0..12 {
                app.frame();
                let scene = app.ui.scene.borrow();
                let opacity = app.ui.semantics.borrow().iter()
                    .filter(|(_, m)| AsRef::<str>::as_ref(&m.label) == "Copy message")
                    .map(|(n, _)| {
                        let mut o = 1.; let mut at = Some(n);
                        while let Some(n) = at { o *= scene.effects(n).opacity; at = scene.parent(n); } o
                    }).fold(0f32, f32::max);
                intermediate |= opacity > 0. && opacity < 1.;
                drop(scene);
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            assert!(intermediate, "{template}: actions must fade, not appear at once");
            assert_eq!(app.error(), None);
        }
    }

}
