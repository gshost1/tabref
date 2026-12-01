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

#[cfg(feature = "fault-inject")]
fn fault_after_dispatch(name: &str, fault: &str) {
    if std::env::var_os("TABREF_CONFORMANCE_FAULT_CHILD").is_none() {
        if crate::common::live() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--ignored", "--nocapture"])
                .env("TABREF_CONFORMANCE_FAULT_CHILD", "1")
                .env("TABREF_FAULT", fault)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "fault child: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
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
        #[ignore = "fault points land with E3b"]
        fn $name() {
            fault_after_dispatch(
                concat!("actions::", stringify!($name)),
                concat!("after_dispatch:", $point),
            );
        }
    };
}

#[cfg(feature = "fault-inject")]
fault_test!(c14_close_tab_after_dispatch_is_uncertain, "close_tab");
#[cfg(feature = "fault-inject")]
fault_test!(c14_detach_after_dispatch_is_uncertain, "detach");
#[cfg(feature = "fault-inject")]
fault_test!(c14_navigate_after_dispatch_is_uncertain, "navigate");
#[cfg(feature = "fault-inject")]
fault_test!(c14_drop_socket_after_dispatch_is_uncertain, "drop_socket");

/// §10.4: Legacy Select dispatches synthetic input and change events.
/// §10.4: Legacy Scroll uses page script and emits no wheel input.
/// A trusted focus event cannot distinguish script focus from input focus.
#[test]
fn c15_every_action_uses_trusted_input() {
    run_foreground(&[("/", HTML)], config(), |page| {
        let mut failures = Vec::new();
        for (target, action, event) in [
            (named("Operate"), Action::Click { count: 1 }, "click"),
            (named("Field"), Action::Fill { text: "A".into() }, "input"),
            (named("Field"), Action::Type { text: "B".into() }, "input"),
            (named("Field"), Action::Append { text: "C".into() }, "input"),
            (
                named("Choice"),
                Action::Select {
                    option: "Two".into(),
                },
                "change",
            ),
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
            let expected_events = if page.legacy && matches!(action, Action::Select { .. }) {
                observed.as_slice() == [json!(["input", false]), json!(["change", false])]
            } else if page.legacy && matches!(action, Action::Scroll(_)) {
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
