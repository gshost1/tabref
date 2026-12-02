use std::collections::VecDeque;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpTransport, WebSocketTransport};
use tabref_core::{
    AppError, Deadline,
    contract::{
        ActOptions, Action, Delivery, Engine, EngineConfig, Locator, SettleEnd, Since, Target,
    },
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

struct EndChildLoadOnFlush {
    socket: WebSocketTransport,
    events: VecDeque<String>,
    after_page_turn: bool,
    flushes: Arc<AtomicUsize>,
}

impl CdpTransport for EndChildLoadOnFlush {
    fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
        let call: Value = serde_json::from_str(text).unwrap();
        if call["method"] != "Runtime.evaluate" {
            return self.socket.send_text(text, deadline);
        }
        let expression = call["params"]["expression"].as_str().unwrap_or_default();
        if call["params"]["awaitPromise"] == true && expression.contains("new MessageChannel()") {
            self.after_page_turn = true;
        }
        if self.after_page_turn
            && expression.ends_with(".flushCoverage()")
            && self.flushes.fetch_add(1, Ordering::Relaxed) == 0
        {
            for method in ["Page.frameStartedLoading", "Page.frameStoppedLoading"] {
                self.events.push_back(
                    json!({
                        "method": method,
                        "sessionId": call["sessionId"],
                        "params": {"frameId": "fixture-child"},
                    })
                    .to_string(),
                );
            }
        }
        self.socket.send_text(text, deadline)
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        self.events
            .pop_front()
            .map_or_else(|| self.socket.receive_text(deadline), Ok)
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        self.events
            .pop_front()
            .map_or_else(|| self.socket.poll_text(), |event| Ok(Some(event)))
    }
}

#[test]
fn a_child_load_ending_during_sync_requires_another_settlement_sync() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<input aria-label='Name'>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    command
        .call(
            "Page.bringToFront",
            json!({}),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    let endpoint = chrome.browser.endpoint().unwrap();
    let flushes = Arc::new(AtomicUsize::new(0));
    let transport = EndChildLoadOnFlush {
        socket: WebSocketTransport::connect(&endpoint.websocket_url, deadline()).unwrap(),
        events: VecDeque::new(),
        after_page_turn: false,
        flushes: Arc::clone(&flushes),
    };
    let mut engine = MirrorEngine::new(
        CdpConnection::new(Box::new(transport)),
        EngineConfig::default(),
    );
    let tab = &page.target_id;
    engine.look(tab, None, None, deadline()).unwrap();
    let outcome = engine
        .act(
            tab,
            Target::Locate(Locator {
                name: Some("Name".into()),
                ..Locator::default()
            }),
            Action::Fill { text: "Ada".into() },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(matches!(outcome.delivery, Delivery::Delivered { .. }));
    assert_eq!(flushes.load(Ordering::Relaxed), 2, "{outcome:?}");
    engine.shutdown(deadline());
}

struct TimeOutSettlementFlush {
    socket: WebSocketTransport,
    timed_out: Arc<AtomicBool>,
    after_page_turn: bool,
}

impl CdpTransport for TimeOutSettlementFlush {
    fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
        let call: Value = serde_json::from_str(text).unwrap();
        if call["method"] == "Runtime.evaluate" {
            let expression = call["params"]["expression"].as_str().unwrap_or_default();
            if call["params"]["awaitPromise"] == true && expression.contains("new MessageChannel()")
            {
                self.after_page_turn = true;
            }
            if self.after_page_turn
                && expression.ends_with(".flushCoverage()")
                && !self.timed_out.swap(true, Ordering::Relaxed)
            {
                std::thread::sleep(deadline.remaining());
                return Err(deadline.timeout_error());
            }
        }
        self.socket.send_text(text, deadline)
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        self.socket.receive_text(deadline)
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        self.socket.poll_text()
    }
}

#[test]
fn a_settlement_read_timeout_reports_the_elapsed_hard_cap() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<input aria-label='Name'>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    command
        .call(
            "Page.bringToFront",
            json!({}),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    let endpoint = chrome.browser.endpoint().unwrap();
    let timed_out = Arc::new(AtomicBool::new(false));
    let transport = TimeOutSettlementFlush {
        socket: WebSocketTransport::connect(&endpoint.websocket_url, deadline()).unwrap(),
        timed_out: Arc::clone(&timed_out),
        after_page_turn: false,
    };
    let hard_cap_ms = 1_000;
    let mut config = EngineConfig::default();
    config.settle.hard_cap_ms = hard_cap_ms;
    let mut engine = MirrorEngine::new(CdpConnection::new(Box::new(transport)), config);
    let outcome = engine
        .act(
            &page.target_id,
            Target::Locate(Locator {
                name: Some("Name".into()),
                ..Locator::default()
            }),
            Action::Fill { text: "Ada".into() },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(timed_out.load(Ordering::Relaxed));
    assert_eq!(outcome.settle.end, SettleEnd::Capped, "{outcome:?}");
    assert!(outcome.settle.ms >= hard_cap_ms, "{outcome:?}");
    assert!(matches!(outcome.delivery, Delivery::Delivered { .. }));
    engine.shutdown(deadline());
}
