use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpTransport, PageSession};
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport, LegacyScrollHead};
use tabref_core::contract::{
    ActOptions, Action, Delivery, Engine, EngineConfig, Readback, ScrollTo, Target,
};
use tabref_core::{AppError, Deadline, RefEntry, RefId, RefMap, RefStore, new_snapshot_id};
use tabref_page::engine::{LegacyEngine, control_id};
use tabref_page::{ElementToken, ScrollOutcome};

use super::{
    PAGE_STEP, ScrollLoop, TargetSpec, direct_loop, end_summary, not_found_head, report, run_loop,
};
use crate::commands::legacy_receipt::scroll_loop_data;
use crate::output::outcome::Outcome;
use crate::session::Session;

const NEEDLE: &str = "Never present";
const URL: &str = "https://example.test/";
const TIME_CAP: &str = "time cap (8 s or session deadline)";

#[test]
fn normal_scroll_until_and_to_end_match_direct_02() {
    assert_parity(
        Some(NEEDLE),
        false,
        true,
        "\"Never present\" is not on the page after 2 scrolls; stopped at the bottom",
    );
    assert_parity(
        None,
        false,
        true,
        "scrolled down 2 times; stopped at the bottom",
    );
}

#[test]
fn removed_anchor_time_cap_matches_direct_02() {
    assert_parity(
        Some(NEEDLE),
        true,
        true,
        "\"Never present\" is not on the page after 2 scrolls; stopped at the time cap (8 s or session deadline); more may load",
    );
}

#[test]
fn page_scroll_until_and_to_end_match_direct_02() {
    assert_parity(
        Some(NEEDLE),
        false,
        false,
        "\"Never present\" is not on the page after 2 scrolls; stopped at the bottom",
    );
    assert_parity(
        None,
        false,
        false,
        "scrolled down 2 times; stopped at the bottom",
    );
}

fn assert_parity(until: Option<&str>, remove_anchor: bool, in_container: bool, text: &str) {
    let tab = "T".to_owned();
    let page = PageSession {
        target_id: tab.clone(),
        session_id: "S".into(),
    };
    let token = ElementToken {
        target_id: tab.clone(),
        frame_id: "F".into(),
        loader_id: "L".into(),
        backend_node_id: 21,
    };
    let entry = RefEntry {
        role: "button".into(),
        name: Some("Anchor".into()),
        token: token.to_string(),
    };
    let snapshot = new_snapshot_id();
    let scratch = Scratch(std::env::temp_dir().join(format!("tabref-scroll-parity-{snapshot}")));
    let store = RefStore::new(&scratch.0);
    let mut map = RefMap::new(&tab, URL);
    let element = map.push(entry.clone());
    store.save(&snapshot, &map).unwrap();
    let target = in_container.then(|| RefId::new(snapshot, element).to_string());
    let (direct_connection, direct_sent, deadline) = script(remove_anchor);
    let mut session =
        Session::with_scripted_page(direct_connection, store.clone(), page.clone(), deadline);
    let input = ScrollLoop::new("down", None, until).unwrap();
    let spec = target
        .as_deref()
        .map(|target| TargetSpec::from_arg(target).unwrap());
    let (total, head) = direct_loop(&mut session, spec.as_ref(), &input, deadline).unwrap();
    let direct = input
        .render(&mut session, in_container, total, head)
        .unwrap();
    assert_eq!(direct.text, text);
    assert_eq!(direct.data["steps"], 2);
    assert_eq!(direct.data["end_confirmed"], !remove_anchor);

    let (candidate_connection, candidate_sent, deadline) = script(remove_anchor);
    let mut session =
        Session::with_scripted_page(candidate_connection, store, page.clone(), deadline);
    let words = until.map(|text| [text.to_owned()]);
    let mut candidate = run_loop(
        &mut session,
        "down",
        target.as_deref(),
        None,
        (words.as_ref().map(<[_; 1]>::as_slice), until.is_none()),
    )
    .unwrap();
    assert_eq!(
        *candidate_sent.lock().unwrap(),
        *direct_sent.lock().unwrap()
    );
    assert_eq!(candidate.text.as_bytes(), direct.text.as_bytes());
    candidate.data["quiet_ms"] = json!(0);

    let (mut connection, engine_sent, deadline) = script(remove_anchor);
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    engine.adopt_session(&tab, page);
    let id = control_id(&token);
    engine.bind_snapshot(&tab, vec![(token, entry.role, entry.name)]);
    let dy = f64::from(PAGE_STEP);
    let scroll = until.map_or(ScrollTo::End { dx: 0.0, dy }, |text| ScrollTo::Until {
        text: text.into(),
        dx: 0.0,
        dy,
    });
    let engine = engine
        .act(
            &tab,
            if in_container {
                Target::Id(id)
            } else {
                Target::Page
            },
            Action::Scroll(scroll),
            ActOptions::default(),
            deadline,
        )
        .unwrap();
    assert_eq!(*engine_sent.lock().unwrap(), *direct_sent.lock().unwrap());
    assert_eq!(engine.delivery, Delivery::Delivered { verified: true });
    assert_eq!(
        engine.readback,
        Some(Readback::Scroll {
            moved_px: 600,
            at_end: direct.data["at_end"].as_bool().unwrap(),
            site: if in_container { "element" } else { "page" }.into(),
        })
    );
    let mut legacy = engine.legacy.unwrap();
    let rendered = render_legacy_receipt(&legacy, until);
    assert_eq!(rendered.text.as_bytes(), direct.text.as_bytes());
    let mut direct_data = direct.data.clone();
    direct_data["quiet_ms"] = json!(0);
    assert_eq!(
        serde_json::to_vec(&candidate.data).unwrap(),
        serde_json::to_vec(&direct_data).unwrap()
    );
    assert_eq!(
        serde_json::to_vec(&rendered.data).unwrap(),
        serde_json::to_vec(&direct_data).unwrap()
    );

    let Some(LegacyReadback::Scroll(scroll)) = &mut legacy.readback else {
        panic!("missing scroll readback");
    };
    scroll.quiet_ms = 0;
    assert_eq!(
        serde_json::to_vec(&legacy).unwrap(),
        serde_json::to_vec(&legacy_receipt(&direct)).unwrap()
    );
}

fn render_legacy_receipt(legacy: &LegacyReport, until: Option<&str>) -> Outcome {
    let Some(LegacyReadback::Scroll(scroll)) = &legacy.readback else {
        panic!("missing scroll readback");
    };
    let head = legacy.scroll_head.as_ref().unwrap();
    let step = f64::from(PAGE_STEP);
    let cap = head.capped.then_some(TIME_CAP);
    let reason = cap.unwrap_or("stopped at the bottom");
    let mut output = report("down", step, scroll);
    output.data.as_object_mut().unwrap().extend(
        scroll_loop_data(head, step, cap)
            .as_object_mut()
            .map(std::mem::take)
            .unwrap(),
    );
    output.data["until"] = json!(until);
    output.data["aged_out_requests"] = json!(scroll.aged_out_requests);
    output.data["quiet_ms"] = json!(0);
    output.data["first_item"] = json!(scroll.first);
    output.data["last_item"] = json!(scroll.last);
    output.text = match until {
        Some(text) => not_found_head(text, u64::from(head.steps), reason, head.capped),
        None => end_summary(
            "down",
            step,
            u64::from(head.steps),
            scroll,
            (reason, head.capped),
        ),
    };
    output
}

/// Projects the direct Outcome into a LegacyReport without settle-window timing.
fn legacy_receipt(direct: &Outcome) -> LegacyReport {
    let data = &direct.data;
    LegacyReport {
        readback: Some(LegacyReadback::Scroll(ScrollOutcome {
            moved: data["moved"].as_bool().unwrap(),
            watched: true,
            at_end: data["at_end"].as_bool().unwrap(),
            items: data["new_items"].as_u64().unwrap(),
            aged_out_requests: data["aged_out_requests"].as_u64().unwrap(),
            first: serde_json::from_value(data["first_item"].clone()).unwrap(),
            last: serde_json::from_value(data["last_item"].clone()).unwrap(),
            lines: serde_json::from_value(data["new_lines"].clone()).unwrap(),
            loading: data["loading"].as_bool().unwrap(),
            hidden: data["hidden"].as_bool().unwrap(),
            unwatched: data["unwatched"].as_bool().unwrap(),
            ..ScrollOutcome::default()
        })),
        scroll_head: Some(LegacyScrollHead {
            steps: serde_json::from_value(data["steps"].clone()).unwrap(),
            found: data["found"].as_bool().unwrap(),
            capped: !data["cap"].is_null(),
            end_confirmed: data["end_confirmed"].as_bool().unwrap(),
        }),
        ..LegacyReport::default()
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Sent = Arc<Mutex<Vec<Value>>>;

fn script(remove_anchor: bool) -> (CdpConnection, Sent, Deadline) {
    let deadline = Deadline::after(if remove_anchor { 400 } else { 5_000 }).unwrap();
    let sent = Sent::default();
    let connection = CdpConnection::new(Box::new(ScrollScript {
        sent: Arc::clone(&sent),
        replies: VecDeque::new(),
        steps: 0,
        removes_anchor: remove_anchor,
        detached_anchor: false,
        delay_reply: false,
        deadline,
    }));
    (connection, sent, deadline)
}

struct ScrollScript {
    sent: Sent,
    replies: VecDeque<String>,
    steps: usize,
    removes_anchor: bool,
    detached_anchor: bool,
    delay_reply: bool,
    deadline: Deadline,
}

impl ScrollScript {
    fn call_function(&mut self, function: &str) -> Value {
        let value = if function.starts_with("function(needle)") {
            json!(false)
        } else if function.starts_with("function(dx, dy, nearViews, requestMaxAge, watchEnd)") {
            self.steps += 1;
            match self.steps {
                1 => {
                    self.detached_anchor = self.removes_anchor;
                    json!({"moved": true, "movedPx": 600})
                }
                2 => json!({"near": true}),
                _ => panic!("unexpected scroll step"),
            }
        } else if function.contains("const state = win[key]")
            && function.contains("state.planned = false")
        {
            json!({"started": 1})
        } else if function.contains("win.requestAnimationFrame") {
            json!(true)
        } else if function.starts_with("function(budget, lineChars)") {
            json!({"atEnd": !self.detached_anchor})
        } else if function.contains("inserted: state.added.length") {
            json!({"inserted": 0, "items": 0})
        } else {
            panic!("unexpected scroll script: {function}");
        };
        json!({"result":{"value":value}})
    }
}

impl CdpTransport for ScrollScript {
    fn send_text(&mut self, text: &str, _deadline: Deadline) -> Result<(), AppError> {
        let request: Value = serde_json::from_str(text)?;
        let params = &request["params"];
        let result = match request["method"].as_str().unwrap() {
            "Page.getFrameTree" => json!({"frameTree":{"frame":{"id":"F","loaderId":"L"}}}),
            "Accessibility.getPartialAXTree" => json!({"nodes":[{
                "nodeId":"anchor","backendDOMNodeId":21,"ignored":false,
                "role":{"value":"button"},"name":{"value":"Anchor"}
            }]}),
            "DOM.resolveNode" => {
                let object = if self.detached_anchor {
                    "detached"
                } else {
                    "anchor"
                };
                json!({"object":{"objectId":object}})
            }
            "Runtime.callFunctionOn" => {
                self.call_function(params["functionDeclaration"].as_str().unwrap())
            }
            "Runtime.evaluate" => self.call_function(
                params["expression"]
                    .as_str()
                    .unwrap()
                    .trim_start_matches('('),
            ),
            "Runtime.releaseObject" | "Network.enable" => json!({}),
            "Network.disable" => {
                self.delay_reply = self.detached_anchor;
                json!({})
            }
            method => panic!("unexpected CDP method: {method}"),
        };
        self.replies.push_back(
            json!({
                "id":request["id"], "sessionId":request["sessionId"], "result":result
            })
            .to_string(),
        );
        self.sent.lock().unwrap().push(request);
        Ok(())
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        if std::mem::take(&mut self.delay_reply) {
            let remaining = self.deadline.remaining();
            assert!(!remaining.is_zero() && remaining < deadline.remaining());
            std::thread::sleep(remaining);
        }
        self.replies
            .pop_front()
            .ok_or_else(|| deadline.timeout_error())
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        Ok(self.replies.pop_front())
    }
}
