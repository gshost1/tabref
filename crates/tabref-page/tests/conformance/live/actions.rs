use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use tabref_core::contract::{
    ActOptions, Action, Deadline, Delivery, Event, Readback, RefusalCode, ScrollTo, Since, Target,
    apply,
};

use super::harness::{Page, config, named, run};

pub(super) const HTML: &str = include_str!("actions.html");
pub(super) const NEXT: &str = "<!doctype html><title>Next page</title><p>New document</p>";

pub(super) fn upload_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/conformance/live/actions.html")
}

#[test]
#[ignore = "needs a fault-inject hook (engine)"]
fn c14_transport_fault_after_dispatch_is_uncertain() {
    fault_after_dispatch();
}

fn fault_after_dispatch() {
    run(&[("/", HTML)], config(), |page| {
        const FAULT: &str = "after_dispatch:drop_socket";
        if std::env::var("TABREF_FAULT").as_deref() != Ok(FAULT) {
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "actions::c14_transport_fault_after_dispatch_is_uncertain",
                    "--ignored",
                    "--nocapture",
                ])
                .env("TABREF_FAULT", FAULT)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "fault child: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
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

#[test]
fn c15_every_action_uses_trusted_input() {
    run(&[("/", HTML)], config(), |page| {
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
                "scroll",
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
            if !result
                .as_ref()
                .is_ok_and(|o| matches!(o.delivery, Delivery::Delivered { .. }))
                || !observed.contains(&json!([event, true]))
                || observed.iter().any(|event| event[1] != true)
            {
                failures.push(format!(
                    "{action:?}: expected trusted {event}; got {observed:?}, delivery {result:?}"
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
    if page.records && !navigated {
        let after = page.look();
        assert_eq!(apply(&before, &set).as_ref(), Ok(&after));
    }
}

#[test]
fn c17_fill_type_and_select_read_back_the_field() {
    run(&[("/", HTML)], config(), |page| {
        for (action, expected) in [
            (Action::Fill { text: "Ada".into() }, "Ada"),
            (
                Action::Type {
                    text: " Lovelace".into(),
                },
                "Ada Lovelace",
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
