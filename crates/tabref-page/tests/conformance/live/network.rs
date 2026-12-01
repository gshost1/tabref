use std::time::Instant;

use tabref_core::contract::{ActOptions, Action, Change, Deadline, Settle, SettleEnd, Since};

use super::{
    harness::{config, named, run_at},
    server,
};

fn assert_legacy_settle(settle: &Settle, deadline_expired: bool) {
    assert!(
        matches!(settle.end, SettleEnd::Quiet | SettleEnd::Capped)
            || (settle.end == SettleEnd::Deadline && deadline_expired),
        "{settle:?}; deadline expired: {deadline_expired}"
    );
    let legacy_cap_ms = 5_000;
    assert!(settle.ms <= legacy_cap_ms + 250, "{settle:?}");
}

/// §10.4: Legacy uses 0.2.1's settle constants and does not report Busy.
#[test]
fn c19_waits_for_fetch_but_bounds_dom_churn() {
    run_at(config(), server::url, false, |page| {
        page.eval("onRun = () => fetch('/delay/400').then(r => r.text()).then(text => statusNode().textContent = text); window.statusNode = () => document.querySelector('#status'); true");
        let fetched = page.click("Run").settle;
        assert_eq!(page.eval("statusNode().textContent"), "Finished");
        assert_eq!(page.eval("onRun = () => { fetch('/delay/400'); const ticker = document.querySelector('#ticker'); setInterval(() => { ticker.textContent += '.'; }, 20); }; true"), true);
        let busy = page.click("Run").settle;
        assert_eq!(fetched.end, SettleEnd::Quiet, "{fetched:?}");
        assert!((400..=730).contains(&fetched.ms), "{fetched:?}");
        if page.legacy {
            assert_legacy_settle(&busy, false);
        } else {
            assert_eq!(busy.end, SettleEnd::Busy, "{busy:?}");
            assert!((300..=1_000).contains(&busy.ms), "{busy:?}");
        }
    });
}

/// §10.4: Legacy ignores the configured hard cap.
#[test]
fn c20_pending_request_reaches_hard_cap_or_command_deadline() {
    run_at(config(), server::url, false, |page| {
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
            assert_legacy_settle(&capped, false);
            assert_legacy_settle(&short, deadline_expired);
        } else {
            assert_eq!(
                capped.end,
                SettleEnd::Capped,
                "{capped:?}; deadline: {short:?}"
            );
            assert!((900..=1_150).contains(&capped.ms), "{capped:?}");
            assert_eq!(short.end, SettleEnd::Deadline, "{short:?}");
        }
    });
}

#[test]
fn c21_preexisting_streams_do_not_hold_settle() {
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
            assert!(settle.ms < 1_000, "{settle:?}");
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
    });
}
