use std::time::Instant;

use tabref_core::ErrorCode;
use tabref_core::contract::{Deadline, ElementState, Event, WaitFor, WaitOutcome};

use super::{
    harness::{TabSetup::ForegroundDownload, config, named, run_at},
    server,
};

fn held(outcome: WaitOutcome) -> bool {
    match outcome {
        WaitOutcome::Text { held } | WaitOutcome::Gone { held } | WaitOutcome::Idle { held } => {
            held
        }
        WaitOutcome::Url(url) => url.is_some_and(|url| url.ends_with("#ready")),
        WaitOutcome::Element(state) => state.held,
        WaitOutcome::Download(event) => matches!(event, Some(Event::Download { .. })),
    }
}

#[test]
fn c23_each_wait_resolves_and_times_out() {
    run_at(config(), server::url, ForegroundDownload, |page| {
        const TIMEOUT_MS: u64 = 300;
        const TRIGGER_MS: u64 = 80;
        let mut failures = Vec::new();
        for (condition, preparation, trigger) in [
            (
                WaitFor::Text("Updated status".into()),
                "",
                "statusNode.textContent = 'Updated status'",
            ),
            (
                WaitFor::Gone("Updated status".into()),
                "",
                "statusNode.remove()",
            ),
            (WaitFor::Url("#ready".into()), "", "location.hash = 'ready'"),
            (
                WaitFor::Idle,
                "window.idleAbort = new AbortController(); window.idleTraffic = setInterval(() => { fetch('/delay/4000', { signal: idleAbort.signal }).catch(() => {}); }, 25)",
                "clearInterval(idleTraffic); idleAbort.abort()",
            ),
            (
                WaitFor::Element {
                    target: named("Wait target"),
                    state: ElementState::Enabled,
                },
                "",
                "document.querySelector('#waitButton').disabled = false",
            ),
            (
                WaitFor::Download,
                "",
                "const frame = document.createElement('iframe'); frame.hidden = true; frame.src = '/download'; document.body.append(frame);",
            ),
        ] {
            page.eval(&format!(
                "window.statusNode = document.querySelector('#status'); {preparation}; true"
            ));
            let limit = Deadline::after(TIMEOUT_MS).unwrap();
            let timed_out = page.engine.wait(&page.tab, condition.clone(), limit);
            let elapsed_ms = limit.elapsed().as_millis();
            let timeout = match &timed_out {
                Ok(outcome) => !held(outcome.clone()),
                Err(error) => error.code == ErrorCode::Timeout,
            };
            if !timeout
                || !(u128::from(TIMEOUT_MS - 100)..=u128::from(TIMEOUT_MS + 200))
                    .contains(&elapsed_ms)
            {
                failures.push(format!(
                    "{condition:?}: expected timeout near {TIMEOUT_MS} ms, got {timed_out:?} after {elapsed_ms} ms"
                ));
            }
            let started = Instant::now();
            page.eval(&format!(
                "setTimeout(() => {{ {trigger}; }}, {TRIGGER_MS}); true"
            ));
            let limit = Deadline::after(2_000).unwrap();
            let success = page.engine.wait(&page.tab, condition.clone(), limit);
            let elapsed_ms = started.elapsed().as_millis();
            if !success.as_ref().is_ok_and(|outcome| held(outcome.clone()))
                || !(u128::from(TRIGGER_MS - 10)..1_000).contains(&elapsed_ms)
            {
                failures.push(format!(
                    "{condition:?}: expected success after the {TRIGGER_MS} ms trigger and before 1000 ms, got {success:?} after {elapsed_ms} ms"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
