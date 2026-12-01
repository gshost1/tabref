use tabref_core::contract::{ActOptions, Action, Change, Deadline, SettleEnd, Since};

use super::{
    harness::{config, named, run_at},
    server,
};

#[test]
fn c19_waits_for_fetch_but_bounds_dom_churn() {
    run_at(config(), server::url, false, |page| {
        page.eval("onRun = () => fetch('/delay/400').then(r => r.text()).then(text => statusNode().textContent = text); window.statusNode = () => document.querySelector('#status'); true");
        let fetched = page.click("Run").settle;
        assert_eq!(page.eval("statusNode().textContent"), "Finished");
        assert_eq!(page.eval("new Promise(resolve => { onRun = () => {}; const ticker = document.querySelector('#ticker'); setInterval(() => { ticker.textContent += '.'; resolve(true); }, 20); })"), true);
        let busy = page.click("Run").settle;
        assert_eq!(fetched.end, SettleEnd::Quiet, "{fetched:?}");
        assert!((400..=730).contains(&fetched.ms), "{fetched:?}");
        assert_eq!(busy.end, SettleEnd::Busy, "{busy:?}");
        assert!((300..=1_000).contains(&busy.ms), "{busy:?}");
    });
}

#[test]
fn c20_pending_request_reaches_hard_cap_or_command_deadline() {
    run_at(config(), server::url, false, |page| {
        page.eval("onRun = () => fetch('/delay/1200'); true");
        let capped = page.click("Run").settle;
        let deadline = page.engine.act(
            &page.tab,
            named("Run"),
            Action::Click { count: 1 },
            ActOptions::default(),
            Deadline::after(600).unwrap(),
        );
        assert_eq!(
            capped.end,
            SettleEnd::Capped,
            "{capped:?}; deadline: {deadline:?}"
        );
        assert!((900..=1_150).contains(&capped.ms), "{capped:?}");
        let deadline = deadline.unwrap().settle;
        assert_eq!(deadline.end, SettleEnd::Deadline, "{deadline:?}");
        assert!((500..=700).contains(&deadline.ms), "{deadline:?}");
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
        if page.records {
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
