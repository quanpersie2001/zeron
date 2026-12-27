use std::{cell::Cell, rc::Rc};

use serde_json::{Value as Json, json};
use zgx_desktop::{WindowFactory, WindowHandle, WindowOptions};
use zgx_script::Value;

use super::{json_value, template_consent};
use crate::engine;

struct Sheet {
    id: String,
    window: WindowHandle,
    device: Option<String>,
    answer: Rc<Cell<Option<bool>>>,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        match self.answer.replace(Some(false)) {
            None => self.window.close(),
            Some(true) => {
                crate::chat::harnesses_changed(self.device.as_deref());
                crate::agents::reload();
            }
            Some(false) => {}
        }
    }
}

// Never repoint an open sheet: a click belongs only to the request it showed.
pub(super) fn watch(windows: WindowFactory) -> impl FnMut(Json) {
    let mut open: Option<Sheet> = None;
    move |mut frame| {
        let mut item = frame["item"].take();
        let id = item["id"].take();
        let Some(id) = id.as_str() else {
            open = None;
            return;
        };
        if open.as_ref().is_some_and(|s| s.id == id) {
            return;
        }
        let device = item["device"].as_str().map(str::to_owned);
        let answer = Rc::new(Cell::new(None));
        let answered = answer.clone();
        let request = id.to_owned();
        let options = WindowOptions { resizable: false, ..crate::zeron_window(460., 244.) };
        let window = windows.open(options, move |cx| {
            let host = template_consent::sheet_host(cx);
            host.shared("provider_consent", json_value(&item));
            let decide = {
                let (id, answered) = (request.clone(), answered.clone());
                move |allow: bool| {
                    if answered.get().is_some() {
                        return;
                    }
                    answered.set(Some(allow));
                    let params = json!({ "id": id, "allow": allow });
                    engine::get().spawn(async move {
                        let _ = engine::get().call("DecideProviderChange", params).await;
                    });
                }
            };
            let click = decide.clone();
            let window = cx.window.clone();
            host.action("providers.decide", move |value| {
                click(matches!(value, Value::Bool(true)));
                window.close();
            });
            crate::serve_sheet(cx, host, "template_consent.luau", false);
            cx.on_closed(move || decide(false));
        });
        open = Some(Sheet { id: id.to_owned(), window, device, answer });
    }
}
