use tabref_core::ErrorCode;
use tabref_core::contract::{Deadline, ElementState, Event, WaitFor, WaitOutcome};

use super::{
    harness::{config, named, run_at},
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
    run_at(config(), server::url, true, |page| {
        let mut failures = Vec::new();
        for (condition, preparation, trigger, timeout_ms) in [
            (
                WaitFor::Text("Updated status".into()),
                "",
                "statusNode.textContent = 'Updated status'",
                150,
            ),
            (
                WaitFor::Gone("Updated status".into()),
                "",
                "statusNode.remove()",
                150,
            ),
            (
                WaitFor::Url("#ready".into()),
                "",
                "location.hash = 'ready'",
                150,
            ),
            (WaitFor::Idle, "", "", 1),
            (
                WaitFor::Element {
                    target: named("Wait target"),
                    state: ElementState::Enabled,
                },
                "",
                "document.querySelector('#waitButton').disabled = false",
                150,
            ),
            (
                WaitFor::Download,
                "onRun = () => { const frame = document.createElement('iframe'); frame.hidden = true; frame.src = '/download'; document.body.append(frame); };",
                "",
                150,
            ),
        ] {
            let limit = Deadline::after(timeout_ms).unwrap();
            let timed_out = page.engine.wait(&page.tab, condition.clone(), limit);
            let timeout = match &timed_out {
                Ok(outcome) => !held(outcome.clone()),
                Err(error) => error.code == ErrorCode::Timeout,
            };
            if !timeout || !limit.is_expired() {
                failures.push(format!(
                    "{condition:?}: expected deadline timeout, got {timed_out:?}"
                ));
            }
            page.eval(&format!("window.statusNode = document.querySelector('#status'); {preparation}; setTimeout(() => {{ {trigger}; }}, 80); true"));
            if condition == WaitFor::Download {
                let _ = page.click("Run");
            }
            let success = page.engine.wait(
                &page.tab,
                condition.clone(),
                Deadline::after(2_500).unwrap(),
            );
            if !success.as_ref().is_ok_and(|outcome| held(outcome.clone())) {
                failures.push(format!("{condition:?}: expected success, got {success:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
