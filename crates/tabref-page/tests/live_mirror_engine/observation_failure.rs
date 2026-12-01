use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpTransport, WebSocketTransport};
use tabref_core::{
    AppError, Deadline,
    contract::{ActOptions, Action, Delivery, Engine, EngineConfig, Locator, Since, Target},
};
use tabref_page::engine::MirrorEngine;

use super::fixtures::visible;
use crate::common::{Chrome, connect_to, deadline, eval, launch, live, open_tab, serve};

struct FailEnvironment {
    socket: WebSocketTransport,
    armed: Arc<AtomicBool>,
    after_click: bool,
    reply_id: Option<u64>,
}

impl FailEnvironment {
    fn install(chrome: &Chrome, after_click: bool) -> (MirrorEngine, Arc<AtomicBool>) {
        let endpoint = chrome.browser.endpoint().unwrap();
        let armed = Arc::new(AtomicBool::new(false));
        let transport = Self {
            socket: WebSocketTransport::connect(&endpoint.websocket_url, deadline()).unwrap(),
            armed: Arc::clone(&armed),
            after_click,
            reply_id: None,
        };
        (
            MirrorEngine::new(
                CdpConnection::new(Box::new(transport)),
                EngineConfig::default(),
            ),
            armed,
        )
    }

    fn reply(&mut self, text: String) -> String {
        if self.reply_id.is_some() {
            let message: Value = serde_json::from_str(&text).unwrap();
            if let Some(id) = self.reply_id
                && message["id"].as_u64() == Some(id)
            {
                self.reply_id = None;
                let message = if self.after_click {
                    "No node with given id found"
                } else {
                    "Frame is detached."
                };
                return json!({"id": id, "error": {"code": -32000, "message": message}})
                    .to_string();
            }
        }
        text
    }
}

impl CdpTransport for FailEnvironment {
    fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
        let call: Value = serde_json::from_str(text).unwrap();
        if self.after_click
            && call["method"] == "Input.dispatchMouseEvent"
            && call["params"]["type"] == "mouseReleased"
        {
            self.armed.store(true, Ordering::Relaxed);
        }
        if call["method"] == "Runtime.evaluate"
            && call["params"]["expression"]
                .as_str()
                .is_some_and(|expr| expr.ends_with(".environment()"))
            && self.armed.swap(false, Ordering::Relaxed)
        {
            self.reply_id = call["id"].as_u64();
        }
        self.socket.send_text(text, deadline)
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        let text = self.socket.receive_text(deadline)?;
        Ok(self.reply(text))
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        let text = self.socket.poll_text()?;
        Ok(text.map(|text| self.reply(text)))
    }
}

#[test]
fn unchanged_look_retries_a_failed_environment_read() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<dialog><p>New modal</p><button>Dismiss</button></dialog>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let (mut engine, armed) = FailEnvironment::install(&chrome, false);
    let before = engine.look(tab, None, None, deadline()).unwrap().model;
    assert!(!visible(&before.dialogs, "New modal"));
    eval(
        &mut command,
        &page.session_id,
        "document.querySelector('dialog').showModal()",
    );
    armed.store(true, Ordering::Relaxed);
    let error = engine.look(tab, None, None, deadline()).unwrap_err();
    assert!(tabref_cdp::is_protocol_error(&error), "{error:?}");
    let recovered = engine.look(tab, None, None, deadline()).unwrap().model;
    assert!(visible(&recovered.dialogs, "New modal"), "{recovered:?}");
    engine.shutdown(deadline());
}

#[test]
fn failed_post_click_read_keeps_delivery_and_requests_a_fresh_look() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        r#"<button onclick="this.remove(); document.querySelector('dialog').showModal()">Submit</button><dialog><p>Update sent</p><button>Dismiss</button></dialog>"#,
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let (mut engine, armed) = FailEnvironment::install(&chrome, true);
    engine.look(tab, None, None, deadline()).unwrap();
    let outcome = engine
        .act(
            tab,
            Target::Locate(Locator {
                name: Some("Submit".into()),
                ..Locator::default()
            }),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(!armed.load(Ordering::Relaxed));
    assert!(
        matches!(outcome.delivery, Delivery::Delivered { .. }),
        "{outcome:?}"
    );
    assert!(matches!(outcome.changes, Since::Gone), "{outcome:?}");
    let recovered = engine.look(tab, None, None, deadline()).unwrap().model;
    assert!(visible(&recovered.dialogs, "Update sent"), "{recovered:?}");
    engine.shutdown(deadline());
}
