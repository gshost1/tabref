use std::path::PathBuf;

use serde_json::{Value, json};
use tabref_core::contract::{
    ActOptions, Action, Deadline, Delivery, Event, Readback, RefusalCode, ScrollTo, Since, Target,
    apply,
};

use super::harness::{Page, config, named, run, run_foreground};

pub(super) const HTML: &str = include_str!("actions.html");
pub(super) const NEXT: &str = "<!doctype html><title>Next page</title><p>New document</p>";

pub(super) fn upload_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/conformance/live/actions.html")
}

pub(super) const LEGACY_FAULT_SKIP: &str = "SKIPPED: legacy has no fault points, §10.4";

/// §10.4: Fault rows apply to MirrorEngine only; legacy says so on stderr.
/// The child's stderr is passed through so c26 sees what the engine wrote.
#[cfg(feature = "fault-inject")]
fn fault_after_dispatch(name: &str, fault: &str) {
    use std::io::Write;
    if std::env::var_os("TABREF_CONFORMANCE_FAULT_CHILD").is_none() {
        if !crate::common::live() {
            return;
        }
        if std::env::var_os(super::harness::SILENCE_CHILD).is_some() {
            std::panic::set_hook(Box::new(|_| {}));
        }
        match std::env::var("TABREF_ENGINE").as_deref() {
            Ok("mirror") => {}
            Ok("legacy") | Err(std::env::VarError::NotPresent) => {
                let line = format!("{name}: {LEGACY_FAULT_SKIP}\n");
                std::io::stderr().write_all(line.as_bytes()).unwrap();
                return;
            }
            other => panic!("expected TABREF_ENGINE=legacy or mirror, got {other:?}"),
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture", "--color", "never"])
            .env("TABREF_CONFORMANCE_FAULT_CHILD", "1")
            .env("TABREF_FAULT", fault)
            .output()
            .unwrap();
        std::io::stderr().write_all(&output.stderr).unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && super::observations::one_passing_test(name, &stdout),
            "fault child: {stdout}"
        );
        return;
    }
    run(&[("/", HTML)], config(), |page| {
        let outcome = page
            .engine
            .act(
                &page.tab,
                named("Operate"),
                Action::Click { count: 1 },
                ActOptions::default(),
                crate::common::deadline(),
            )
            .expect("a fault after dispatch is not a refusal");
        assert!(
            matches!(outcome.delivery, Delivery::Uncertain { .. }),
            "{outcome:?}"
        );
    });
}

#[cfg(feature = "fault-inject")]
macro_rules! fault_test {
    ($name:ident, $point:literal) => {
        #[test]
        fn $name() {
            fault_after_dispatch(
                concat!("actions::", stringify!($name)),
                concat!("after_dispatch:", $point),
            );
        }
    };
}

#[cfg(feature = "fault-inject")]
#[test]
fn fault_child_must_print_exactly_one_passing_row() {
    use super::observations::one_passing_test;
    let row = "actions::c14_detach_after_dispatch_is_uncertain";
    let result = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 31 filtered out";
    let pass = format!("\nrunning 1 test\ntest {row} ... ok\n\n{result}; finished in 0.58s\n\n");
    assert!(one_passing_test(row, &pass));
    let ignored = pass.replace("... ok", "... ignored").replace(
        "1 passed; 0 failed; 0 ignored",
        "0 passed; 0 failed; 1 ignored",
    );
    let broken_count = pass.replace("31 filtered out", "x filtered out");
    for stdout in [
        format!("noise\n{pass}"),
        format!("{pass}noise\n"),
        ignored,
        broken_count,
    ] {
        assert!(!one_passing_test(row, &stdout), "{stdout:?}");
    }
}

#[cfg(feature = "fault-inject")]
fault_test!(c14_close_tab_after_dispatch_is_uncertain, "close_tab");
#[cfg(feature = "fault-inject")]
fault_test!(c14_detach_after_dispatch_is_uncertain, "detach");
#[cfg(feature = "fault-inject")]
fault_test!(c14_navigate_after_dispatch_is_uncertain, "navigate");
#[cfg(feature = "fault-inject")]
fault_test!(c14_drop_socket_after_dispatch_is_uncertain, "drop_socket");

/// §5: Select on both engines fires one synthetic input and one change.
/// §10.4: Legacy Scroll uses page script and emits no wheel input.
/// A trusted focus event cannot distinguish script focus from input focus.
#[test]
fn c15_every_action_uses_trusted_input() {
    run_foreground(&[("/", HTML)], config(), |page| {
        let mut failures = select_fires_one_input_and_one_change(page);
        for (target, action, event) in [
            (named("Operate"), Action::Click { count: 1 }, "click"),
            (named("Field"), Action::Fill { text: "A".into() }, "input"),
            (named("Field"), Action::Type { text: "B".into() }, "input"),
            (named("Field"), Action::Append { text: "C".into() }, "input"),
            (named("Check"), Action::SetChecked(true), "change"),
            (
                Target::Page,
                Action::Press {
                    key: "Tab".into(),
                    in_target: false,
                },
                "keydown",
            ),
            (named("Field"), Action::Focus, "focusin"),
            (named("Operate"), Action::Hover, "mousemove"),
            (
                Target::Page,
                Action::Scroll(ScrollTo::By { dx: 0.0, dy: 120.0 }),
                "wheel",
            ),
            (
                Target::Css("#upload".into()),
                Action::Upload {
                    files: vec![upload_file()],
                },
                "change",
            ),
        ] {
            page.eval("inputEvents.length = 0");
            let result = page.engine.act(
                &page.tab,
                target,
                action.clone(),
                ActOptions::default(),
                crate::common::deadline(),
            );
            let events =
                page.eval("new Promise(resolve => setTimeout(() => resolve(inputEvents), 50))");
            let observed = events.as_array().unwrap();
            let expected_events = if page.legacy && matches!(action, Action::Scroll(_)) {
                observed.as_slice() == [json!(["scroll", true])]
            } else {
                observed.contains(&json!([event, true]))
                    && observed.iter().all(|event| event[1] == true)
            };
            if !result
                .as_ref()
                .is_ok_and(|o| matches!(o.delivery, Delivery::Delivered { .. }))
                || !expected_events
            {
                failures.push(format!(
                    "{action:?}: unexpected {event} events {observed:?}, delivery {result:?}"
                ));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// §5: Option steps apart must still fire exactly one input and one change.
fn select_fires_one_input_and_one_change(page: &mut Page<'_>) -> Vec<String> {
    let mut failures = Vec::new();
    for (label, value) in [("Three", "three"), ("One", "one"), ("Two", "two")] {
        page.eval("inputEvents.length = 0");
        let result = page.engine.act(
            &page.tab,
            named("Choice"),
            Action::Select {
                option: label.into(),
            },
            ActOptions::default(),
            crate::common::deadline(),
        );
        let events =
            page.eval("new Promise(resolve => setTimeout(() => resolve(inputEvents), 50))");
        let observed = events.as_array().unwrap();
        let form_events: Vec<_> = observed
            .iter()
            .filter(|event| event[0] == "input" || event[0] == "change")
            .map(|event| event[0].as_str().unwrap())
            .collect();
        let others_trusted = observed
            .iter()
            .filter(|event| event[0] != "input" && event[0] != "change")
            .all(|event| event[1] == true);
        let selected = page.eval("document.querySelector('#choice').value");
        if !result
            .as_ref()
            .is_ok_and(|o| matches!(o.delivery, Delivery::Delivered { .. }))
            || form_events != ["input", "change"]
            || !others_trusted
            || selected != value
        {
            failures.push(format!(
                "Select {label}: events {observed:?}, value {selected}, delivery {result:?}"
            ));
        }
    }
    failures
}

#[test]
fn c16_action_receipt_versions_and_navigation_agree() {
    run(&[("/", HTML), ("/next", NEXT)], config(), |page| {
        receipt(page, "Operate", false);
        receipt(page, "Navigate", true);
    });
}

/// §4: Legacy has no model replay history.
fn receipt(page: &mut Page<'_>, name: &str, navigated: bool) {
    let before = page.look();
    let outcome = page.click(name);
    let Since::Changes(set) = outcome.changes else {
        panic!("{name}: action must report a ChangeSet");
    };
    assert_eq!(set.from, before.version, "{name}");
    assert_eq!(set.navigated, navigated, "{name}");
    assert_eq!(
        outcome
            .events
            .iter()
            .any(|e| matches!(e, Event::Navigated { .. })),
        navigated,
        "{name}: events {:?}",
        outcome.events
    );
    if page.legacy {
        assert!(set.overflow && set.records.is_empty(), "{set:?}");
        assert!(outcome.legacy.is_some());
        page.legacy_gone(before.version);
    } else {
        assert!(!set.overflow, "{set:?}");
        assert!(outcome.legacy.is_none());
        if !navigated {
            let after = page.look();
            assert_eq!(apply(&before, &set).as_ref(), Ok(&after));
        }
    }
}

#[test]
fn c17_exact_readback_set_and_written_values() {
    run_foreground(&[("/", HTML)], config(), |page| {
        for (action, expected) in [
            (Action::Fill { text: "Ada".into() }, "Ada"),
            (
                Action::Type {
                    text: " Lovelace".into(),
                },
                "Ada Lovelace",
            ),
            (
                Action::Append {
                    text: " Jr.".into(),
                },
                "Ada Lovelace Jr.",
            ),
        ] {
            let outcome = page.act(named("Field"), action);
            let actual = page.eval("document.querySelector('#field').value");
            assert_eq!(actual, expected);
            assert_eq!(
                outcome.readback,
                Some(Readback::Field {
                    value: Some(expected.into())
                })
            );
        }
        let outcome = page.act(
            named("Choice"),
            Action::Select {
                option: "Two".into(),
            },
        );
        assert_eq!(page.eval("document.querySelector('#choice').value"), "two");
        assert_eq!(
            outcome.readback,
            Some(Readback::Selected {
                label: "Two".into(),
                value: "two".into()
            })
        );
        let upload = page.act(
            Target::Css("#upload".into()),
            Action::Upload {
                files: vec![upload_file()],
            },
        );
        let file = page.eval("document.querySelector('#upload').files[0].name");
        assert!(
            matches!(upload.readback, Some(Readback::Files { names, .. }) if names == [file.as_str().unwrap()])
        );
        let focus = page.act(named("Field"), Action::Focus);
        assert_eq!(focus.readback, Some(Readback::Focus { focused: true }));
        assert_eq!(page.eval("document.activeElement.id"), "field");
        let before = page.eval("scrollY").as_f64().unwrap();
        let scroll = page.act(
            Target::Page,
            Action::Scroll(ScrollTo::By { dx: 0.0, dy: 120.0 }),
        );
        let delta = page.eval("scrollY").as_f64().unwrap() - before;
        assert_eq!(delta, 120.0);
        assert!(
            matches!(scroll.readback, Some(Readback::Scroll { moved_px, at_end: false, .. }) if f64::from(moved_px) == delta),
            "{:?}; scrollY delta: {delta}",
            scroll.readback
        );
        for (target, action) in [
            (named("Operate"), Action::Click { count: 1 }),
            (named("Check"), Action::SetChecked(true)),
            (named("Operate"), Action::Hover),
            (
                Target::Page,
                Action::Press {
                    key: "Escape".into(),
                    in_target: false,
                },
            ),
            (
                named("Field"),
                Action::Press {
                    key: "Escape".into(),
                    in_target: true,
                },
            ),
        ] {
            assert_eq!(page.act(target, action).readback, None);
        }
    });
}

pub(super) fn no_input(page: &mut Page<'_>) -> Value {
    page.eval("inputEvents.length")
}

pub(super) fn refuse(
    page: &mut Page<'_>,
    tab: &str,
    target: Target,
    action: Action,
    deadline: Deadline,
) -> (Option<RefusalCode>, usize) {
    match page.engine.act(
        &tab.to_owned(),
        target,
        action,
        ActOptions::default(),
        deadline,
    ) {
        Err(refusal) => (Some(refusal.code), refusal.candidates.len()),
        Ok(_) => (None, 0),
    }
}
