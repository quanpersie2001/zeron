use super::*;
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Waker},
};
use zgx_script::testing::TestApp;

type Sending = Pin<Box<dyn Future<Output = Result<(), Outcome>>>>;

fn pending_chat() -> (TestApp, Rc<View>, Sending) {
    let app = TestApp::new(|runtime| {
        ScriptHost::new(
            runtime,
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/activity_fixture.luau"),
        )
    });
    let view = Rc::new(View {
        session: app.host.shared("test.session", Value::Nil),
        messages: app.host.shared("test.messages", Value::Nil),
        draft: app.host.shared("test.draft", Value::Nil),
        rpc: RefCell::default(),
        open: RefCell::default(),
        pending: RefCell::default(),
        subagents: app.host.shared("test.subagents", Value::Nil),
        generation: Cell::new(0),
        snapshot: Cell::new(false),
    });
    CHATS.with(|chats| {
        chats.made(
            "new-chat",
            json!({ "id": "new-chat", "config": { "harness": "codex" } }),
        );
        chats.made("other-chat", json!({ "id": "other-chat" }));
    });
    view.open_chat(Some("new-chat".into()));
    let sender = view.clone();
    let mut sending: Sending = Box::pin(async move {
        sender
            .send(Value::record([
                ("session", Value::from("new-chat")),
                ("message_id", Value::from("first-message")),
                ("text", Value::from("Find the startup bug")),
                ("fresh", Value::Bool(true)),
                ("harness", Value::from("codex")),
                (
                    "attachments",
                    Value::List(
                        vec![Value::record([
                            ("path", Value::from("/tmp/startup.txt")),
                            ("on_host", Value::Bool(true)),
                        ])]
                        .into(),
                    ),
                ),
            ]))
            .await
    });
    assert!(
        sending
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    view.heard_frame(json!({ "reset": [] }));
    (app, view, sending)
}

fn messages(view: &View) -> Json {
    view.messages
        .with_untracked(|value| serde_json::from_str(&value.to_json()).unwrap())
}

#[test]
fn first_prompt_survives_switching_chats_before_the_engine_saves_it() {
    let (_app, view, _sending) = pending_chat();
    let original = messages(&view);
    assert_eq!(original[0]["id"], "first-message");

    view.open_chat(Some("other-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    assert_eq!(
        messages(&view),
        json!([]),
        "the prompt belongs only to its chat"
    );

    view.open_chat(Some("new-chat".into()));
    assert_eq!(
        messages(&view),
        original,
        "restore the prompt before the next transcript frame"
    );
    view.heard_frame(json!({ "reset": [] }));
    assert_eq!(
        messages(&view),
        original,
        "the first prompt and its attachments must survive navigation"
    );

    view.open_chat(None);
    view.open_chat(Some("new-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    assert_eq!(
        messages(&view),
        original,
        "visiting the new-chat page must also preserve the prompt"
    );

    let saved = json!({ "id": "first-message", "role": "user", "createdAt": now_seconds() * 1000,
        "parts": [{ "id": "text", "kind": "text", "text": "Find the startup bug" }] });
    view.heard_frame(json!({ "reset": [saved] }));
    assert_eq!(
        messages(&view).as_array().unwrap().len(),
        1,
        "the engine's copy replaces the local prompt"
    );
    assert!(!view.pending.borrow().contains_key("new-chat"));
    view.heard_frame(json!({ "reset": [] }));
    assert_eq!(messages(&view), json!([]));
}

#[test]
fn a_send_that_fails_while_away_keeps_its_prompt_and_retry() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    let run = json!({ "kind": "run", "messageId": "first-message", "request": { "prompt": "Find the startup bug" } });
    view.mark_failed("new-chat", "first-message", Some(run.clone()));
    assert_eq!(messages(&view), json!([]));

    view.open_chat(Some("new-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    assert_eq!(messages(&view)[0]["waiting"], "failed");
    assert_eq!(view.pending.borrow()["new-chat"][0].retry, Some(run));

    let mut retry = Box::pin(view.retry(Value::record([
        ("id", Value::from("new-chat")),
        ("message", Value::from("first-message")),
    ])));
    assert!(
        retry
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(messages(&view)[0]["waiting"], "sending");
}

#[test]
fn a_rejected_fresh_side_send_has_only_the_restored_draft_to_retry() {
    // Both a rejected configuration (no run) and a rejected QueueCommand (a
    // prepared run) must release the real View's optimistic message.
    for retry in [None, Some(json!({ "kind": "run", "messageId": "first-message" }))] {
        let (_app, view, sending) = pending_chat();
        drop(sending);
        view.reject_send("new-chat", "first-message", retry, true);
        assert!(!view.pending.borrow().contains_key("new-chat"));
        assert_eq!(messages(&view), json!([]));

        // Draft retries get a new id. Exercise send's pending insertion and the
        // transcript acknowledgement, then republish to catch a resurrected row.
        let mut retry = Box::pin(view.send(Value::record([
            ("session", Value::from("new-chat")),
            ("message_id", Value::from("retry-message")),
            ("text", Value::from("Find the startup bug")),
            ("fresh", Value::Bool(true)),
            ("harness", Value::from("codex")),
        ])));
        assert!(retry.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
        assert_eq!(messages(&view).as_array().unwrap().len(), 1);
        assert_eq!(messages(&view)[0]["id"], "retry-message");
        view.heard_frame(json!({ "reset": [{
            "id": "retry-message", "role": "user", "createdAt": now_seconds() * 1000,
            "parts": [{ "id": "text", "kind": "text", "text": "Find the startup bug" }]
        }] }));
        view.publish_messages();
        assert!(!view.pending.borrow().contains_key("new-chat"));
        assert_eq!(messages(&view).as_array().unwrap().len(), 1);
        assert_eq!(messages(&view)[0]["id"], "retry-message");
        drop(retry);
    }
}

#[test]
fn a_fresh_side_config_rejection_removes_the_pending_message_before_returning() {
    let (_app, view, sending) = pending_chat();
    drop(sending);
    view.forget_pending("new-chat", "first-message");
    CHATS.with(|chats| {
        chats.chats.borrow_mut().get_mut("new-chat").unwrap()["parentChatId"] = json!("main");
        *chats.rpc.borrow_mut() = None;
    });
    let mut sending = Box::pin(view.send(Value::record([
        ("session", Value::from("new-chat")),
        ("message_id", Value::from("side-message")),
        ("text", Value::from("Try the side")),
        ("fresh", Value::Bool(true)),
        ("harness", Value::from("codex")),
    ])));
    assert_eq!(
        sending.as_mut().poll(&mut Context::from_waker(Waker::noop())),
        std::task::Poll::Ready(Err("offline")),
    );
    view.publish_messages();
    assert_eq!(messages(&view), json!([]));
    assert!(!view.pending.borrow().contains_key("new-chat"));
}

#[test]
fn a_fresh_side_send_checks_its_accepted_destination_before_publishing_or_uploading() {
    let (_app, view, sending) = pending_chat();
    drop(sending);
    view.forget_pending("new-chat", "first-message");
    for changed in [None, Some("deviceId"), Some("spaceId"), Some("parentChatId"), Some("branch"), Some("cwd"), Some("childKind")] {
        CHATS.with(|chats| {
            let mut row = json!({
                "id": "new-chat", "deviceId": "host", "spaceId": "project", "parentChatId": "main",
                "branch": "topic", "cwd": "/tmp/project", "config": { "harness": "codex" },
            });
            if let Some(key) = changed {
                row[key] = json!(if key == "childKind" { "subagent" } else { "changed" });
            }
            chats.chats.borrow_mut().insert("new-chat".into(), row);
            chats.starting.borrow_mut().remove("new-chat");
            *chats.rpc.borrow_mut() = None;
        });
        let mut sending = Box::pin(view.send(Value::record([
            ("session", Value::from("new-chat")), ("message_id", Value::from("side-message")),
            ("text", Value::from("Try the side")), ("fresh", Value::Bool(true)),
            ("harness", Value::from("codex")),
            ("_side_destination", Value::record([
                ("device", Value::from("host")), ("project", Value::from("project")),
                ("parent", Value::from("main")), ("branch", Value::from("topic")),
                ("cwd", Value::from("/tmp/project")),
            ])),
        ])));
        assert_eq!(
            sending.as_mut().poll(&mut Context::from_waker(Waker::noop())),
            std::task::Poll::Ready(Err(if changed.is_some() { "history_conflict" } else { "offline" })),
            "changed destination: {changed:?}",
        );
        assert!(!view.pending.borrow().contains_key("new-chat"));
        if changed.is_some() {
            CHATS.with(|chats| assert!(!chats.starting.borrow().contains_key("new-chat")));
        }
    }
}

#[test]
fn a_rejected_send_keeps_ordinary_and_engine_held_retries() {
    for held in [false, true] {
        let (_app, view, sending) = pending_chat();
        drop(sending);
        view.pending.borrow_mut().get_mut("new-chat").unwrap()[0].held = held;
        let run = json!({ "kind": "run", "messageId": "first-message" });
        view.reject_send("new-chat", "first-message", Some(run.clone()), held);
        view.publish_messages();
        let pending = view.pending.borrow();
        let prompt = &pending["new-chat"][0];
        assert_eq!(prompt.waiting, "failed");
        assert_eq!(prompt.held, held);
        assert_eq!(prompt.retry, Some(run));
        assert_eq!(messages(&view)[0]["waiting"], "failed");
    }
}

#[test]
fn a_saved_first_prompt_stays_visible_after_the_sending_indicator_expires() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    view.open_chat(Some("new-chat".into()));
    view.heard_frame(json!({ "reset": [{
        "id": "first-message", "role": "user",
        "createdAt": (now_seconds() - SEND_GRACE_SECONDS as i64 - 1) * 1000,
        "parts": [{ "id": "text", "kind": "text", "text": "Find the startup bug" }]
    }] }));
    assert_eq!(messages(&view)[0]["text"], "Find the startup bug");
    assert!(messages(&view)[0]["waiting"].is_null());
    assert!(!view.pending.borrow().contains_key("new-chat"));
}

#[test]
fn command_rejection_retries_once_through_the_engine_and_keeps_the_message_id() {
    use std::task::Poll;

    let (_app, view, _sending) = pending_chat();
    assert_eq!(messages(&view)[0]["waiting"], "sending");
    let rejected = json!([{
        "messageId": "first-message", "commandId": "attempt-1", "status": "rejected",
        "failure": "Install the project command before retrying",
    }]);
    view.follow_send_commands("other-chat", &rejected);
    assert_eq!(messages(&view)[0]["waiting"], "sending");
    view.follow_send_commands("new-chat", &rejected);
    assert_eq!(messages(&view)[0]["waiting"], "failed");
    assert_eq!(messages(&view)[0]["send_error"], "Install the project command before retrying");
    assert!(view.pending.borrow()["new-chat"][0].retry.is_none(), "the engine owns this retry");

    let args = || json_value(json!({ "id": "new-chat", "message": "first-message" }));
    let mut cx = Context::from_waker(Waker::noop());
    let retries = Cell::new(0);
    let mut retry = Box::pin(view.retry_with(args(), |params| {
        retries.set(retries.get() + 1);
        assert_eq!(params, json!({ "chatId": "new-chat", "messageId": "first-message" }));
        std::future::pending()
    }));
    assert!(retry.as_mut().poll(&mut cx).is_pending());
    view.follow_send_commands("new-chat", &rejected);
    assert_eq!(messages(&view)[0]["waiting"], "sending", "a replay cannot fail the new attempt");
    let mut duplicate = Box::pin(view.retry_with(args(), |_| {
        retries.set(retries.get() + 1);
        std::future::ready(Ok(()))
    }));
    assert_eq!(duplicate.as_mut().poll(&mut cx), Poll::Ready(Ok(())));
    assert_eq!(retries.get(), 1);

    view.follow_send_commands("new-chat", &json!([{
        "messageId": "first-message", "commandId": "attempt-2", "status": "applied",
    }]));
    assert_eq!(messages(&view)[0]["waiting"], "sending", "acceptance isn't a user row");
    let saved = json!({ "id": "first-message", "role": "user", "createdAt": now_seconds() * 1000,
        "parts": [{ "id": "text", "kind": "text", "text": "Find the startup bug" }] });
    view.heard_frame(json!({ "reset": [saved] }));
    view.follow_send_commands("new-chat", &rejected);
    assert!(!view.pending.borrow().contains_key("new-chat"));
    assert_eq!(messages(&view).as_array().unwrap().len(), 1);
    assert_eq!(messages(&view)[0]["id"], "first-message");
    assert!(messages(&view)[0]["send_error"].is_null());
}

#[test]
fn an_engine_rejection_without_a_reason_still_allows_retry() {
    let (_app, view, _sending) = pending_chat();
    view.follow_send_commands("new-chat", &json!([{
        "messageId": "first-message", "commandId": "attempt-1", "status": "rejected",
    }]));
    assert_eq!(messages(&view)[0]["waiting"], "failed");
    assert!(messages(&view)[0]["send_error"].is_null());

    let mut retry = Box::pin(view.retry_with(
        json_value(json!({ "id": "new-chat", "message": "first-message" })),
        |params| {
            assert_eq!(params, json!({ "chatId": "new-chat", "messageId": "first-message" }));
            std::future::ready(Err("offline"))
        },
    ));
    assert_eq!(retry.as_mut().poll(&mut Context::from_waker(Waker::noop())), std::task::Poll::Ready(Err("offline")));
    assert_eq!(messages(&view)[0]["waiting"], "failed");
}

fn held_send(id: &str, failure: Option<&str>) -> Json {
    json!({
        "id": format!("send-{id}"),
        "chatId": "other-chat",
        "messageId": id,
        "prompt": "look at this\n\nAttached images (local files \u{2014} open them to view):\n- pending://u1/a.png",
        "createdAt": 1_000,
        "failure": failure,
    })
}

#[test]
fn a_send_in_the_engines_outbox_shows_even_after_a_restart() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    view.heard_frame(json!({ "reset": [] }));

    view.follow_held(&[held_send("m1", None)]);
    let shown = messages(&view);
    assert_eq!(shown[0]["id"], "m1");
    assert_eq!(shown[0]["text"], "look at this");
    assert_eq!(shown[0]["waiting"], "sending");

    view.follow_held(&[held_send("m1", None)]);
    assert_eq!(messages(&view).as_array().unwrap().len(), 1);
}

#[test]
fn a_failed_send_in_the_outbox_reads_failed_and_comes_back() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    let failed = held_send("m1", Some("the file is too large"));
    view.follow_held(std::slice::from_ref(&failed));
    assert_eq!(messages(&view)[0]["waiting"], "failed");
    assert_eq!(messages(&view)[0]["send_error"], "the file is too large");
    {
        let pending = view.pending.borrow();
        let prompt = &pending["other-chat"][0];
        assert!(prompt.held, "the engine retries it, not a command from here");
        assert!(prompt.retry.is_none());
    }
    let mut retry = Box::pin(view.retry_with(
        json_value(json!({ "id": "other-chat", "message": "m1" })),
        |params| {
            assert_eq!(params, json!({ "chatId": "other-chat" }));
            view.follow_held(std::slice::from_ref(&failed));
            assert!(messages(&view)[0]["send_error"].is_null());
            view.follow_send_commands("other-chat", &json!([{
                "messageId": "m1", "commandId": "send-m1", "status": "pending",
            }]));
            std::future::ready(Err("offline"))
        },
    ));
    assert_eq!(retry.as_mut().poll(&mut Context::from_waker(Waker::noop())), std::task::Poll::Ready(Err("offline")));
    assert_eq!(messages(&view)[0]["waiting"], "failed");
    assert_eq!(messages(&view)[0]["send_error"], "the file is too large");

    view.follow_held(&[held_send("m1", None)]);
    assert_eq!(messages(&view)[0]["waiting"], "sending");
    assert!(messages(&view)[0]["send_error"].is_null());
}

#[test]
fn a_send_leaving_the_outbox_waits_for_the_transcript() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    view.follow_held(&[held_send("m1", None)]);
    view.follow_held(&[]);
    assert_eq!(messages(&view)[0]["waiting"], "sending", "it has only just gone out");
    assert!(!view.pending.borrow()["other-chat"][0].held);
    let saved = json!({ "id": "m1", "role": "user", "createdAt": now_seconds() * 1000,
        "parts": [{ "id": "text", "kind": "text", "text": "look at this" }] });
    view.heard_frame(json!({ "reset": [saved] }));
    assert!(!view.pending.borrow().contains_key("other-chat"));
}

#[test]
fn rejection_before_held_release_surfaces_when_the_outbox_gives_up_ownership() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    view.follow_held(&[held_send("m1", None)]);
    view.follow_send_commands("other-chat", &json!([{
        "messageId": "m1", "commandId": "send-m1", "status": "rejected", "failure": "Upload no longer exists",
    }]));
    assert_eq!(messages(&view)[0]["waiting"], "sending", "the outbox still owns the row");
    view.follow_held(&[]);
    assert_eq!(messages(&view)[0]["waiting"], "failed");
    assert_eq!(messages(&view)[0]["send_error"], "Upload no longer exists");
    assert!(!view.pending.borrow()["other-chat"][0].held);
}

#[test]
fn a_row_leaving_the_outbox_is_the_queues_to_show() {
    let (_app, view, _sending) = pending_chat();
    view.open_chat(Some("other-chat".into()));
    view.heard_frame(json!({ "reset": [] }));
    let mut row = held_send("r1", None);
    row["queueRow"] = json!(true);
    view.follow_held(&[row]);
    assert_eq!(messages(&view)[0]["id"], "r1");
    view.follow_held(&[]);
    assert_eq!(messages(&view), json!([]));
}

#[test]
fn only_a_cloud_chat_on_an_engine_that_knows_the_store_goes_through_it() {
    let knows = json!(["message-queue-v1", "attachment-store-v1"]);
    let older = json!(["message-queue-v1"]);
    assert!(store_takes_files(Some("cloud-machine"), &knows));
    assert!(!store_takes_files(Some("cloud-machine"), &older));
    assert!(!store_takes_files(Some("cloud-machine"), &Json::Null));
    assert!(!store_takes_files(Some("desktop-at-home"), &knows));
    assert!(!store_takes_files(None, &knows));
}

#[test]
fn a_stored_file_is_named_the_way_the_engine_resolves_it() {
    let (reference, transfer) = stored_file("u1", "/Users/me/shots/a b.png");
    assert_eq!(reference, "pending://u1/a b.png");
    assert_eq!(transfer, json!({ "uploadId": "u1", "fileName": "a b.png" }));
    let prompt = with_attachments("look", std::slice::from_ref(&reference), 1);
    assert_eq!(split_attachments(&prompt), ("look".to_owned(), vec![reference]));
}

fn switch_chat_view(chat_id: &str) -> (TestApp, Rc<View>, Vec<Json>) {
    let app = TestApp::new(|runtime| {
        ScriptHost::new(
            runtime,
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/activity_fixture.luau"),
        )
    });
    let view = Rc::new(View {
        session: app.host.shared("test.session", Value::Nil),
        messages: app.host.shared("test.messages", Value::Nil),
        draft: app.host.shared("test.draft", Value::Nil),
        rpc: RefCell::default(),
        open: RefCell::default(),
        pending: RefCell::default(),
        subagents: app.host.shared("test.subagents", Value::Nil),
        generation: Cell::new(0),
        snapshot: Cell::new(false),
    });
    CHATS.with(|chats| {
        chats.made(
            chat_id,
            json!({ "id": chat_id, "config": { "harness": "antigravity" } }),
        );
    });
    view.open_chat(Some(chat_id.into()));
    let existing = vec![
        json!({ "id": "u1", "role": "user", "createdAt": 1_000,
            "parts": [{ "id": "t1", "kind": "text", "text": "write a story" }] }),
        json!({ "id": "a1", "role": "assistant", "createdAt": 2_000,
            "parts": [{ "id": "t2", "kind": "text", "text": "Once upon a time" }] }),
    ];
    view.heard_frame(json!({ "reset": existing }));
    (app, view, existing)
}

#[test]
fn switching_provider_on_send_shows_seam_immediately_and_survives_user_message_landing_before_switch_entry() {
    let (_app, view, existing) = switch_chat_view("switch-chat-1");
    let sender = view.clone();
    let mut sending: Sending = Box::pin(async move {
        sender
            .send(Value::record([
                ("session", Value::from("switch-chat-1")),
                ("message_id", Value::from("m2")),
                ("text", Value::from("tear it to pieces")),
                ("model", Value::from("codex/gpt-5.4")),
            ]))
            .await
    });
    assert!(
        sending
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );

    let shown = messages(&view);
    let rows = shown.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[2]["id"], "switch:m2");
    assert_eq!(rows[2]["role"], "switch");
    assert_eq!(rows[2]["from"], "Antigravity");
    assert_eq!(rows[2]["to"], "Codex");
    assert_eq!(rows[3]["id"], "m2");

    let mut with_m2 = existing.clone();
    with_m2.push(json!({
        "id": "m2", "role": "user", "createdAt": now_seconds() * 1000,
        "parts": [{ "id": "t3", "kind": "text", "text": "tear it to pieces" }]
    }));
    view.heard_frame(json!({ "reset": with_m2 }));
    assert!(!view.pending.borrow().contains_key("switch-chat-1"));
    let shown = messages(&view);
    let rows = shown.as_array().unwrap();
    assert_eq!(rows.len(), 4, "seam must survive user message arriving before switch:<ts>");
    assert_eq!(rows[2]["id"], "switch:m2");
    assert_eq!(rows[3]["id"], "m2");

    let mut with_real_switch = existing;
    with_real_switch.push(json!({
        "id": "switch:1234", "role": "system", "createdAt": now_seconds() * 1000,
        "parts": [{
            "id": "sw", "kind": "switch",
            "fromHarness": "antigravity", "fromName": "Antigravity",
            "toHarness": "codex", "toName": "Codex"
        }]
    }));
    with_real_switch.push(json!({
        "id": "m2", "role": "user", "createdAt": now_seconds() * 1000 + 1,
        "parts": [{ "id": "t3", "kind": "text", "text": "tear it to pieces" }]
    }));
    view.heard_frame(json!({ "reset": with_real_switch }));
    let shown = messages(&view);
    let rows = shown.as_array().unwrap();
    assert_eq!(rows.len(), 4, "real switch replaces optimistic seam without duplication");
    assert_eq!(rows[2]["id"], "switch:1234");
    assert_eq!(rows[2]["role"], "switch");
    assert_eq!(rows[3]["id"], "m2");
    CHATS.with(|c| assert!(!c.pending_switches.borrow().contains_key("switch-chat-1")));
}

#[test]
fn pending_switch_drops_if_assistant_starts_without_a_switch_entry() {
    let (_app, view, existing) = switch_chat_view("switch-chat-2");
    let sender = view.clone();
    let mut sending: Sending = Box::pin(async move {
        sender
            .send(Value::record([
                ("session", Value::from("switch-chat-2")),
                ("message_id", Value::from("m2")),
                ("text", Value::from("next")),
                ("harness", Value::from("codex")),
            ]))
            .await
    });
    assert!(
        sending
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(messages(&view).as_array().unwrap()[2]["id"], "switch:m2");

    let mut with_reply = existing;
    with_reply.push(json!({
        "id": "m2", "role": "user", "createdAt": now_seconds() * 1000,
        "parts": [{ "id": "t3", "kind": "text", "text": "next" }]
    }));
    with_reply.push(json!({
        "id": "a2", "role": "assistant", "createdAt": now_seconds() * 1000 + 5,
        "parts": [{ "id": "t4", "kind": "text", "text": "Sure" }]
    }));
    view.heard_frame(json!({ "reset": with_reply }));
    let rows = messages(&view);
    assert_eq!(rows.as_array().unwrap().len(), 4);
    assert_eq!(rows[2]["id"], "m2");
    assert_eq!(rows[3]["id"], "a2");
    CHATS.with(|c| assert!(!c.pending_switches.borrow().contains_key("switch-chat-2")));
}

#[test]
fn forgetting_pending_prompt_also_clears_its_optimistic_switch() {
    let (_app, view, _existing) = switch_chat_view("switch-chat-3");
    let sender = view.clone();
    let mut sending: Sending = Box::pin(async move {
        sender
            .send(Value::record([
                ("session", Value::from("switch-chat-3")),
                ("message_id", Value::from("m2")),
                ("text", Value::from("cancelled")),
                ("harness", Value::from("codex")),
            ]))
            .await
    });
    assert!(
        sending
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(messages(&view).as_array().unwrap()[2]["id"], "switch:m2");

    view.forget_pending("switch-chat-3", "m2");
    view.publish_messages();
    assert_eq!(messages(&view).as_array().unwrap().len(), 2);
    CHATS.with(|c| assert!(!c.pending_switches.borrow().contains_key("switch-chat-3")));
}

