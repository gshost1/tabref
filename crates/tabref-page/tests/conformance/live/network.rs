use std::time::Instant;

use tabref_core::contract::{
    ActOptions, Action, Change, Deadline, Event, SettleConfig, SettleEnd, Since,
};

use super::{
    harness::{TIMING_ROWS, config, named, run_at},
    server,
};

/// §10.4: Legacy uses 0.2.1's settle constants and does not report Busy.
#[test]
fn c19_waits_for_fetch_but_bounds_dom_churn() {
    let _timing = TIMING_ROWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    run_at(config(), server::url, false, |page| {
        page.eval("onRun = () => fetch('/delay/400').then(r => r.text()).then(text => statusNode().textContent = text); window.statusNode = () => document.querySelector('#status'); true");
        let fetched = page.click("Run").settle;
        assert_eq!(page.eval("statusNode().textContent"), "Finished");
        assert_eq!(page.eval("onRun = () => { fetch('/delay/400'); const ticker = document.querySelector('#ticker'); setInterval(() => { ticker.textContent += '.'; }, 20); }; true"), true);
        let busy = page.click("Run").settle;
        assert_eq!(fetched.end, SettleEnd::Quiet, "{fetched:?}");
        assert!((400..=980).contains(&fetched.ms), "{fetched:?}");
        if page.legacy {
            assert_eq!(busy.end, SettleEnd::Quiet, "{busy:?}");
        } else {
            assert_eq!(busy.end, SettleEnd::Busy, "{busy:?}");
        }
        assert!((300..=1_200).contains(&busy.ms), "{busy:?}");
    });
}

/// §10.4: Legacy ignores the configured hard cap.
#[test]
fn c20_pending_request_reaches_hard_cap_or_command_deadline() {
    let _timing = TIMING_ROWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let mut settings = config();
    settings.settle = SettleConfig {
        hard_cap_ms: 1_000,
        ..settings.settle
    };
    run_at(settings, server::url, false, |page| {
        page.eval("onRun = () => fetch('/delay/1200'); true");
        let capped = page.click("Run").settle;
        let deadline_ms = 600;
        let started = Instant::now();
        let deadline = Deadline::after(deadline_ms).unwrap();
        let short = page.engine.act(
            &page.tab,
            named("Run"),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline,
        );
        let elapsed_ms = started.elapsed().as_millis();
        let deadline_expired = deadline.is_expired();
        assert!(
            elapsed_ms <= u128::from(deadline_ms + 200),
            "{elapsed_ms} ms; {short:?}"
        );
        let short = short.unwrap().settle;
        if page.legacy {
            assert_eq!(capped.end, SettleEnd::Quiet, "{capped:?}");
            assert!((1_200..=1_600).contains(&capped.ms), "{capped:?}");
            assert_eq!(short.end, SettleEnd::Deadline, "{short:?}");
            assert!(deadline_expired, "{short:?}; elapsed {elapsed_ms} ms");
        } else {
            assert_eq!(
                capped.end,
                SettleEnd::Capped,
                "{capped:?}; deadline: {short:?}"
            );
            assert!((900..=1_500).contains(&capped.ms), "{capped:?}");
            assert_eq!(short.end, SettleEnd::Deadline, "{short:?}");
        }
    });
}

#[test]
fn c21_preexisting_streams_do_not_hold_settle() {
    let _timing = TIMING_ROWS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    run_at(
        config(),
        || format!("{}?persistent", server::url()),
        false,
        |page| {
            let ready = page.eval("new Promise(resolve => { const timer = setInterval(() => { if (performance.now() >= 1000 && liveSocket.readyState === 1 && liveSource.readyState === 1 && pollOpen) { clearInterval(timer); resolve(true); } }, 30); setTimeout(() => resolve(false), 3000); })");
            assert_eq!(
                ready, true,
                "long poll, WebSocket and EventSource must all be open"
            );
            let settle = page.click("Run").settle;
            assert_eq!(settle.end, SettleEnd::Quiet, "{settle:?}");
            assert!(settle.ms < 1_500, "{settle:?}");
            assert_eq!(
                page.eval("pollOpen && liveSocket.readyState === 1 && liveSource.readyState === 1"),
                true
            );
        },
    );
}

/// §4: Legacy has no model replay history.
#[test]
fn c22_click_navigation_differs_from_push_state() {
    run_at(config(), server::url, false, |page| {
        let before = page.look();
        page.eval("onRun = () => history.pushState({}, '', '/pushed'); true");
        let pushed = page.click("Run");
        assert!(
            matches!(&pushed.changes, Since::Changes(set) if !set.navigated),
            "{pushed:?}"
        );
        assert_eq!(page.eval("location.pathname"), "/pushed");
        if !page.legacy {
            let since = page.since(before.version);
            let Since::Changes(set) = since else {
                panic!("{since:?}")
            };
            assert!(!set.navigated && !set.overflow, "{set:?}");
            assert!(
                set.records
                    .iter()
                    .any(|record| matches!(record, Change::Url { old, new }
                if old == &before.url && new.ends_with("/pushed"))),
                "{set:?}"
            );
        } else {
            page.legacy_gone(before.version);
        }
        page.eval("onRun = () => { location.href = '/next'; }; true");
        let navigated = page.click("Run");
        assert!(
            matches!(&navigated.changes, Since::Changes(set) if set.navigated),
            "{navigated:?}"
        );
        assert_eq!(page.eval("location.pathname"), "/next");
        assert!(
            navigated
                .events
                .iter()
                .any(|event| matches!(event, Event::Navigated { .. })),
            "{:?}",
            navigated.events
        );
        assert!(
            !pushed
                .events
                .iter()
                .any(|event| matches!(event, Event::Navigated { .. })),
            "pushState must not emit Navigated: {:?}",
            pushed.events
        );
    });
}
