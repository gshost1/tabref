use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpTransport, PageSession};
use tabref_core::{
    AppError, Deadline, ErrorCode, RefStore,
    contract::{EngineConfig, WaitFor},
};
use tabref_page::engine::MirrorEngine;

use super::*;
use crate::session::Session;

pub(crate) static STATE_TEST_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct MirrorTransport {
    inbound: VecDeque<String>,
}

impl CdpTransport for MirrorTransport {
    fn send_text(&mut self, text: &str, _deadline: Deadline) -> Result<(), AppError> {
        let request: Value = serde_json::from_str(text)?;
        let result = match request["method"].as_str().unwrap_or_default() {
            "Target.attachToTarget" => json!({"sessionId": "mirror-session"}),
            "Page.addScriptToEvaluateOnNewDocument" => json!({"identifier": "script"}),
            "Page.getFrameTree" => json!({
                "frameTree": {
                    "frame": {"id": "frame", "loaderId": "loader", "url": "about:blank"}
                }
            }),
            "Page.createIsolatedWorld" => json!({"executionContextId": 1}),
            "Runtime.evaluate" => json!({"result": {}}),
            _ => json!({}),
        };
        let mut reply = json!({"id": request["id"].clone(), "result": result});
        if let Some(session) = request.get("sessionId") {
            reply["sessionId"] = session.clone();
        }
        self.inbound.push_back(reply.to_string());
        Ok(())
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        self.inbound
            .pop_front()
            .ok_or_else(|| deadline.timeout_error())
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        Ok(self.inbound.pop_front())
    }
}

struct StateGuard(Option<EngineState>);

impl Drop for StateGuard {
    fn drop(&mut self) {
        *STATE.lock().expect("state lock") = self.0.take();
    }
}

fn install_owner(session: &Session, owner: BrowserOwner) -> StateGuard {
    let mut state = STATE.lock().expect("state lock");
    let previous = state.take();
    *state = Some(EngineState {
        config: EngineConfig::default(),
        browsers: vec![(session.endpoint().clone(), owner)],
    });
    drop(state);
    StateGuard(previous)
}

fn session(timeout_ms: u64) -> Session {
    Session::with_scripted_page(
        CdpConnection::new(Box::<MirrorTransport>::default()),
        RefStore::new(std::env::temp_dir().join(tabref_core::new_snapshot_id())),
        PageSession {
            target_id: "tab".to_owned(),
            session_id: "session".to_owned(),
        },
        Deadline::after(timeout_ms).expect("test deadline"),
    )
}

fn hold_owner(
    owner: &BrowserOwner,
    duration: Duration,
) -> (thread::JoinHandle<()>, mpsc::Receiver<()>) {
    let owner = Arc::clone(owner);
    let (held_tx, held_rx) = mpsc::channel();
    let competitor = thread::spawn(move || {
        let _guard = owner.lock().expect("competitor lock");
        held_tx.send(()).expect("held notice");
        thread::sleep(duration);
    });
    (competitor, held_rx)
}

fn empty_owner() -> BrowserOwner {
    Arc::new(Mutex::new(None))
}

fn scripted_owner() -> BrowserOwner {
    Arc::new(Mutex::new(Some(MirrorEngine::new(
        CdpConnection::new(Box::<MirrorTransport>::default()),
        EngineConfig::default(),
    ))))
}

#[test]
fn an_in_flight_browser_does_not_lock_another_browser() -> Result<(), AppError> {
    let mut state = EngineState {
        config: EngineConfig::default(),
        browsers: Vec::new(),
    };
    let endpoint = |port| -> Result<BrowserEndpoint, AppError> {
        Ok(BrowserEndpoint {
            websocket_url: tabref_cdp::WebSocketUrl::parse(&format!(
                "ws://127.0.0.1:{port}/devtools/browser/test"
            ))?,
            source: EndpointSource::WebSocketUrl,
            product: None,
            user_agent: None,
        })
    };
    let first_endpoint = endpoint(9222)?;
    let first = state.browser_slot(&first_endpoint);
    let _in_flight = first
        .lock()
        .map_err(|_| AppError::internal("Poisoned browser owner"))?;
    let same = state.browser_slot(&first_endpoint);
    let other = state.browser_slot(&endpoint(9223)?);
    assert!(same.try_lock().is_err());
    assert!(other.try_lock().is_ok());
    Ok(())
}

#[test]
fn stateless_wait_owner_starvation_times_out_at_the_deadline() {
    let _serial = STATE_TEST_LOCK.lock().expect("state test lock");
    let mut session = session(100);
    let owner = empty_owner();
    let _state = install_owner(&session, Arc::clone(&owner));
    let (competitor, held) = hold_owner(&owner, Duration::from_millis(300));
    held.recv_timeout(Duration::from_millis(500))
        .expect("competitor held notice");
    let tab = session.tab_id().expect("test tab");
    let deadline = session.deadline();
    let started = Instant::now();
    let result: Result<(), AppError> = with_wait_engine(&mut session, None, |engine| {
        let _before = engine.look(&tab, None, None, deadline).ok();
        let result = engine.wait(&tab, WaitFor::Text("missing".into()), deadline);
        let _after = engine.look(&tab, None, None, deadline).ok();
        result.map(|_| ())
    });
    let elapsed = started.elapsed();
    competitor.join().expect("competitor thread");
    let error = result.expect_err("starved wait must time out");
    assert_eq!(error.kind(), Some("wait_timeout"));
    assert!(elapsed < Duration::from_millis(180), "elapsed {elapsed:?}");
}

#[test]
fn continuous_wait_owner_starvation_uses_the_mirror_wait_timeout() {
    let mut session = session(100);
    let owner = empty_owner();
    let (competitor, held) = hold_owner(&owner, Duration::from_millis(300));
    held.recv_timeout(Duration::from_millis(500))
        .expect("competitor held notice");
    let tab = session.tab_id().expect("test tab");
    let deadline = session.deadline();
    let mut mirror = MirrorWaitEngine {
        owner,
        config: EngineConfig::default(),
        session: &mut session,
        download_folder: None,
    };
    let started = Instant::now();
    let result = mirror.wait(&tab, WaitFor::Idle, deadline);
    let elapsed = started.elapsed();
    competitor.join().expect("competitor thread");
    let error = result.expect_err("starved continuous wait must time out");
    assert_eq!(error.kind(), Some("wait_timeout"));
    assert!(elapsed < Duration::from_millis(180), "elapsed {elapsed:?}");
}

#[test]
fn engine_owner_starvation_is_a_deadline_error_without_fallback() {
    let _serial = STATE_TEST_LOCK.lock().expect("state test lock");
    let mut session = session(100);
    let owner = empty_owner();
    let _state = install_owner(&session, Arc::clone(&owner));
    let (competitor, held) = hold_owner(&owner, Duration::from_millis(300));
    held.recv_timeout(Duration::from_millis(500))
        .expect("competitor held notice");
    let ran = AtomicBool::new(false);
    let started = Instant::now();
    let result: Result<(), AppError> = with_engine(&mut session, None, |_| {
        ran.store(true, Ordering::SeqCst);
        Ok(())
    });
    let elapsed = started.elapsed();
    competitor.join().expect("competitor thread");
    let error = result.expect_err("starved engine use must time out");
    assert_eq!(error.code, ErrorCode::Timeout);
    assert_eq!(error.kind(), Some("deadline"));
    assert!(!ran.load(Ordering::SeqCst));
    assert!(elapsed < Duration::from_millis(180), "elapsed {elapsed:?}");
}

#[test]
fn owner_released_before_the_deadline_is_acquired_and_used() {
    let mut session = session(200);
    let owner = scripted_owner();
    let (competitor, held) = hold_owner(&owner, Duration::from_millis(40));
    held.recv_timeout(Duration::from_millis(500))
        .expect("competitor held notice");
    let deadline = session.deadline();
    let mut mirror = MirrorWaitEngine {
        owner,
        config: EngineConfig::default(),
        session: &mut session,
        download_folder: None,
    };
    let started = Instant::now();
    let acquired = mirror
        .with_mirror(deadline, |_engine| 42)
        .expect("mirror acquisition");
    let elapsed = started.elapsed();
    competitor.join().expect("competitor thread");
    assert_eq!(acquired, Some(42));
    assert!(elapsed >= Duration::from_millis(35), "elapsed {elapsed:?}");
    assert!(elapsed < Duration::from_millis(160), "elapsed {elapsed:?}");
}
