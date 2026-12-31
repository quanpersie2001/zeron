use super::*;
use std::task::{Context, Waker};
use zgx_script::testing::TestApp;

fn view(app: &TestApp, slot: &str) -> Rc<View> {
    let view = Rc::new(View {
        session: app.host.shared(&format!("{slot}.session"), Value::Nil),
        messages: app.host.shared(&format!("{slot}.messages"), Value::Nil),
        subagents: app.host.shared(&format!("{slot}.subagents"), Value::Nil),
        draft: app.host.shared(&format!("{slot}.draft"), Value::Nil),
        rpc: RefCell::default(),
        open: RefCell::default(),
        pending: RefCell::default(),
        generation: Cell::new(0),
        snapshot: Cell::new(false),
    });
    CHATS.with(|chats| chats.views.borrow_mut().push(Rc::downgrade(&view)));
    view
}

fn prompt() -> Pending {
    Pending {
        id: "submitted".into(),
        words: "Keep this question".into(),
        paths: Vec::new(),
        waiting: "sending",
        failure: None,
        command: None,
        retry: None,
        at: None,
        held: false,
        held_id: None,
        row: false,
        transfers: Vec::new(),
    }
}

fn rows(view: &View) -> Json {
    view.messages
        .with_untracked(|value| serde_json::from_str(&value.to_json()).unwrap())
}

#[test]
fn lane_reopen_adopts_closed_or_main_pending_and_retries_rejection_once() {
    for original_was_closed_lane in [false, true] {
        let app =
            TestApp::new(|runtime| ScriptHost::inline(runtime, "app", "return ui.text { 'x' }"));
        let original = view(&app, "old");
        original.open_chat(Some(
            if original_was_closed_lane {
                "child"
            } else {
                "parent"
            }
            .into(),
        ));
        original
            .pending
            .borrow_mut()
            .insert("child".into(), vec![prompt()]);
        if original_was_closed_lane {
            original.open_chat(None);
            assert!(
                original.open.borrow().is_none(),
                "closing releases the lane and its watches"
            );
        }
        let reopened = view(&app, "new-slot");
        reopened.open_chat(Some("child".into()));
        assert!(!original.pending.borrow().contains_key("child"));
        assert_eq!(rows(&reopened)[0]["id"], "submitted");
        reopened.follow_send_commands("child", &json!([{
            "messageId": "submitted", "commandId": "rejected-command", "status": "rejected", "failure": "host refused"
        }]));
        assert_eq!(rows(&reopened).as_array().unwrap().len(), 1);
        assert_eq!(rows(&reopened)[0]["waiting"], "failed");
        assert_eq!(rows(&reopened)[0]["send_error"], "host refused");
        let calls = Cell::new(0);
        for _ in 0..2 {
            let retry = reopened.retry_with(
                Value::record([
                    ("id", Value::from("child")),
                    ("message", Value::from("submitted")),
                ]),
                |params| {
                    calls.set(calls.get() + 1);
                    assert_eq!(
                        params,
                        json!({ "chatId": "child", "messageId": "submitted" })
                    );
                    async { Ok(()) }
                },
            );
            let mut retry = std::pin::pin!(retry);
            assert_eq!(
                retry.as_mut().poll(&mut Context::from_waker(Waker::noop())),
                std::task::Poll::Ready(Ok(()))
            );
        }
        assert_eq!(calls.get(), 1);
        assert_eq!(rows(&reopened).as_array().unwrap().len(), 1);
        assert_eq!(rows(&reopened)[0]["waiting"], "sending");
        reopened.forget_pending("child", "submitted");
    }
}

#[test]
fn late_send_rejection_resolves_the_pending_owner_after_slot_changes() {
    let app = TestApp::new(|runtime| ScriptHost::inline(runtime, "app", "return ui.text { 'x' }"));
    let original = view(&app, "old");
    original.open_chat(Some("child".into()));
    original
        .pending
        .borrow_mut()
        .insert("child".into(), vec![prompt()]);
    original.open_chat(None);
    let reopened = view(&app, "new-slot");
    reopened.open_chat(Some("child".into()));
    let owner = CHATS
        .with(|chats| chats.pending_owner("child", "submitted"))
        .unwrap();
    assert!(Rc::ptr_eq(&owner, &reopened));
    original.reject_send("child", "submitted", None, true);
    assert!(
        !reopened.pending.borrow().contains_key("child"),
        "the fresh-side draft restoration clears the row in its new owner"
    );
    assert_eq!(rows(&reopened), json!([]));
}

#[test]
fn late_ack_still_finds_the_new_slot_after_transcript_retires_pending() {
    let app = TestApp::new(|runtime| ScriptHost::inline(runtime, "app", "return ui.text { 'x' }"));
    let original = view(&app, "old");
    original.open_chat(Some("child".into()));
    original
        .pending
        .borrow_mut()
        .insert("child".into(), vec![prompt()]);
    original.open_chat(None);
    let reopened = view(&app, "new-slot");
    reopened.open_chat(Some("child".into()));
    reopened.heard_frame(json!({ "reset": [{
        "id": "submitted", "role": "user", "createdAt": 1_762_000_000_000_i64,
        "parts": [{ "id": "text", "kind": "text", "text": "Keep this question" }]
    }] }));
    assert!(!reopened.pending.borrow().contains_key("child"));
    let owner = CHATS
        .with(|chats| chats.pending_owner("child", "submitted"))
        .unwrap();
    assert!(
        Rc::ptr_eq(&owner, &reopened),
        "the late send reply can see the authoritative transcript in the new slot"
    );
    assert_eq!(rows(&reopened).as_array().unwrap().len(), 1);
}
