use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpTransport, ScriptedTransport};
use tabref_core::{
    AppError, Deadline,
    contract::{ActOptions, Action, Engine, EngineConfig, SettleEnd, Target},
};

use super::*;

fn install_script() -> ScriptedTransport {
    ScriptedTransport::new()
        .expect("Target.attachToTarget", json!({"sessionId":"S"}))
        .expect("Runtime.runIfWaitingForDebugger", json!({}))
        .expect("Target.setDiscoverTargets", json!({}))
        .expect("Page.enable", json!({}))
        .expect("Runtime.enable", json!({}))
        .expect("Runtime.addBinding", json!({}))
        .expect(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"identifier":"observer"}),
        )
        .expect(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"identifier":"invalidation"}),
        )
        .expect("Target.setAutoAttach", json!({}))
        .expect(
            "Page.getFrameTree",
            json!({"frameTree":{"frame":{"id":"T","loaderId":"L","url":"about:blank"}}}),
        )
        .expect("Page.createIsolatedWorld", json!({"executionContextId":1}))
        .expect("Runtime.evaluate", json!({"result":{"value":{}}}))
        .expect("Network.enable", json!({}))
}

fn engine(transport: Box<dyn CdpTransport>) -> MirrorEngine {
    MirrorEngine::new(CdpConnection::new(transport), EngineConfig::default())
}

fn deadline() -> Deadline {
    Deadline::after(2_000).unwrap()
}

#[test]
fn a_quiet_page_action_does_not_pay_the_late_navigation_window_when_unrequested() {
    let transport = install_script()
        .expect("Target.attachToTarget", json!({"sessionId":"S2"}))
        .expect("Runtime.runIfWaitingForDebugger", json!({}))
        .expect("Browser.setDownloadBehavior", json!({}))
        .expect("Input.dispatchKeyEvent", json!({}))
        .expect("Input.dispatchKeyEvent", json!({}))
        .expect("Runtime.evaluate", json!({}));
    let mut mirror = engine(transport.boxed());
    let outcome = Engine::act(
        &mut mirror,
        &"T".into(),
        Target::Page,
        Action::Press {
            key: "Escape".into(),
            in_target: false,
        },
        ActOptions {
            follow_late_navigation: false,
            report_navigation_event: true,
        },
        deadline(),
    )
    .unwrap();
    assert_eq!(outcome.settle.end, SettleEnd::Quiet, "{outcome:?}");
    assert!(
        outcome.settle.ms < 50,
        "quiet settle paid {} ms",
        outcome.settle.ms
    );
}

struct LateNavigation {
    inner: ScriptedTransport,
    page_turn: Option<Instant>,
    injected: bool,
}

impl LateNavigation {
    fn event(&self, method: &str, params: Value) -> String {
        json!({"method":method,"sessionId":"S","params":params}).to_string()
    }

    fn events(&self) -> Vec<String> {
        vec![
            self.event("Page.frameStartedLoading", json!({"frameId":"T"})),
            self.event(
                "Page.frameNavigated",
                json!({"frame":{"id":"T","loaderId":"L2","url":"about:blank"}}),
            ),
            self.event("Page.domContentEventFired", json!({})),
        ]
    }
}

impl CdpTransport for LateNavigation {
    fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
        let call: Value = serde_json::from_str(text)?;
        if call["method"] == "Runtime.evaluate"
            && call["params"]["expression"]
                .as_str()
                .is_some_and(|expression| expression.contains("new MessageChannel()"))
        {
            self.page_turn = Some(Instant::now());
        }
        self.inner.send_text(text, deadline)
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        self.inner.receive_text(deadline)
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        if let Some(text) = self.inner.poll_text()? {
            return Ok(Some(text));
        }
        if self.injected
            || self
                .page_turn
                .is_none_or(|at| at.elapsed() < Duration::from_millis(20))
        {
            return Ok(None);
        }
        self.injected = true;
        for event in self.events() {
            self.inner = std::mem::take(&mut self.inner)
                .push_inbound(serde_json::from_str(&event).expect("serialized event"));
        }
        self.inner.poll_text()
    }
}

#[test]
fn a_navigation_arriving_inside_the_late_window_is_still_followed() {
    let transport = LateNavigation {
        inner: install_script().expect("Runtime.evaluate", json!({})),
        page_turn: None,
        injected: false,
    };
    let mut mirror = engine(Box::new(transport));
    let tab = "T".to_owned();
    mirror.hold(&tab, deadline()).unwrap();
    let start = Instant::now();
    let settle = mirror.settle_action(&tab, start, true, deadline()).unwrap();
    assert_eq!(settle.end, SettleEnd::Quiet);
    assert!(
        start.elapsed() >= Duration::from_millis(15),
        "late navigation was not awaited: {:?}",
        start.elapsed()
    );
}

#[test]
fn a_page_turn_cut_off_by_a_commit_waits_for_the_navigation() {
    let transport = LateNavigation {
        inner: install_script().expect_error(
            "Runtime.evaluate",
            -32000,
            "Inspected target navigated or closed",
        ),
        page_turn: None,
        injected: false,
    };
    let mut mirror = engine(Box::new(transport));
    let tab = "T".to_owned();
    mirror.hold(&tab, deadline()).unwrap();
    let start = Instant::now();
    let settle = mirror
        .settle_action(&tab, start, false, deadline())
        .unwrap();
    assert_eq!(settle.end, SettleEnd::Quiet);
    assert!(
        start.elapsed() >= Duration::from_millis(15),
        "settle ended before the navigation committed: {:?}",
        start.elapsed()
    );
}
