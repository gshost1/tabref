use std::io::Read;
use std::net::TcpListener;
use std::time::Duration;

use serde_json::json;
use tabref_cdp::CdpConnection;
use tabref_core::contract::{
    ActOptions, Action, Deadline, Delivery, Engine, EngineConfig, Event, Locator, Readback,
    ScrollTo, Since, Target, WaitFor, WaitOutcome,
};
use tabref_page::{LegacyEngine, engine::MirrorEngine};

use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

fn named(name: &str) -> Target {
    Target::Locate(Locator {
        name: Some(name.into()),
        ..Locator::default()
    })
}

fn activate(command: &mut CdpConnection, tab: &str) {
    command
        .call(
            "Target.activateTarget",
            json!({"targetId": tab}),
            None,
            deadline(),
        )
        .unwrap();
}

#[test]
fn idle_ignores_a_fetch_that_was_open_before_the_wait() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button>Idle test</button>")]);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    mirror.look(tab, None, None, deadline()).unwrap();
    eval(
        &mut command,
        &page.session_id,
        &format!(
            "void fetch('http://{}/pending')",
            listener.local_addr().unwrap()
        ),
    );
    let (mut request, _) = listener.accept().unwrap();
    request
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut head = [0; 256];
    let n = request.read(&mut head).unwrap();
    assert!(String::from_utf8_lossy(&head[..n]).starts_with("GET /pending "));
    assert_eq!(
        mirror
            .wait(tab, WaitFor::Idle, Deadline::after(3_000).unwrap())
            .unwrap(),
        WaitOutcome::Idle { held: true }
    );
    drop(request);
    mirror.shutdown(deadline());
}

#[test]
fn select_fourth_option_sends_one_input_and_one_change_on_each_engine() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        r#"
        <select aria-label="Choice">
          <option>First</option><option style="display:none">Second</option>
          <option>Third</option><option value="four">Fourth</option>
        </select>
        <script>
          window.events = [];
          for (const type of ['input', 'change']) {
            document.querySelector('select').addEventListener(type,
              event => events.push([event.type, event.isTrusted]));
          }
        </script>
    "#,
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let mut legacy_connection = connect_to(&chrome);
    let url = format!("http://127.0.0.1:{port}/");
    let mirror_tab = open_tab(&mut command, &url);
    let legacy_tab = open_tab(&mut command, &url);
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut legacy = LegacyEngine::new(&mut legacy_connection, EngineConfig::default(), None);
    for (engine, page) in [
        (&mut mirror as &mut dyn Engine, mirror_tab),
        (&mut legacy as &mut dyn Engine, legacy_tab),
    ] {
        let out = engine
            .act(
                &page.target_id,
                named("Choice"),
                Action::Select {
                    option: "Fourth".into(),
                },
                ActOptions::default(),
                deadline(),
            )
            .unwrap();
        assert_eq!(out.delivery, Delivery::Delivered { verified: true });
        assert_eq!(
            out.readback,
            Some(Readback::Selected {
                label: "Fourth".into(),
                value: "four".into()
            })
        );
        assert_eq!(
            eval(&mut command, &page.session_id, "events"),
            json!([["input", false], ["change", false]])
        );
    }
    mirror.shutdown(deadline());
}

#[test]
fn click_follows_a_navigation_scheduled_thirty_milliseconds_later() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/",
            r#"<button onclick="setTimeout(() => location.href='/next', 30)">Navigate</button>"#,
        ),
        ("/next", "<title>Next</title><p>New page</p>"),
    ]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    activate(&mut command, &page.target_id);
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let out = mirror
        .act(
            &page.target_id,
            named("Navigate"),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(
        matches!(out.changes, Since::Changes(ref delta) if delta.navigated),
        "{out:?}"
    );
    assert!(
        out.events
            .iter()
            .any(|event| matches!(event, Event::Navigated { url, .. } if url.ends_with("/next"))),
        "{out:?}"
    );
    mirror.shutdown(deadline());
}

#[test]
fn popup_opened_outside_an_action_is_retained_once() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<p>Opener</p>"), ("/popup", "<title>Popup</title>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    mirror
        .look(&page.target_id, None, None, deadline())
        .unwrap();
    let cursor = mirror.events_since(&page.target_id, 0).unwrap().cursor;
    let opened = command
        .call(
            "Runtime.evaluate",
            json!({
                "expression": "Boolean(window.open('/popup'))",
                "returnByValue": true, "userGesture": true
            }),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    assert_eq!(opened["result"]["value"], true, "{opened:?}");
    let end = Deadline::after(3_000).unwrap();
    loop {
        let events = mirror.events_since(&page.target_id, cursor).unwrap().events;
        let count = events
            .iter()
            .filter(|event| {
                matches!(event,
            Event::TabOpened { opener: Some(opener), .. } if opener == &page.target_id)
            })
            .count();
        if count != 0 {
            assert_eq!(count, 1);
            break;
        }
        assert!(!end.is_expired(), "{events:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    mirror.shutdown(deadline());
}

#[test]
fn wheel_scrolls_the_offscreen_outer_scroller_not_its_nested_centre() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        r#"
        <div style="height:2000px"></div>
        <section id="outer" aria-label="Outer panel" style="position:relative;overflow:auto;width:240px;height:120px">
          <div id="inner" style="position:absolute;top:20px;left:60px;overflow:auto;width:120px;height:85px">
            <div style="height:500px">Inner panel</div>
          </div>
          <div style="height:500px">Outer content</div>
        </section>
        <script>
          window.trustedWheel = 0;
          addEventListener('wheel', event => { if (event.isTrusted) trustedWheel++; });
        </script>
    "#,
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    activate(&mut command, &page.target_id);
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let out = mirror
        .act(
            &page.target_id,
            Target::Block("Outer panel".into()),
            Action::Scroll(ScrollTo::By { dx: 0.0, dy: 60.0 }),
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert_eq!(
        eval(
            &mut command,
            &page.session_id,
            "[outer.scrollTop, inner.scrollTop, trustedWheel]"
        ),
        json!([60, 0, 1]),
        "{out:?}"
    );
    mirror.shutdown(deadline());
}
