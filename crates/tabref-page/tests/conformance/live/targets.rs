use std::thread;
use std::time::Duration;

use tabref_core::contract::{Action, Deadline, Locator, NodeId, RefusalCode, ScrollTo, Target};

use super::actions::{HTML, no_input, refuse, upload_file};
use super::harness::{config, named, run, run_with_issuer};
use crate::common::deadline;

fn click() -> Action {
    Action::Click { count: 1 }
}

fn fill() -> Action {
    Action::Fill { text: "Ada".into() }
}

fn upload() -> Action {
    Action::Upload {
        files: vec![upload_file()],
    }
}

/// §2 and §10.4: Legacy IDs resolve across instances, not documents.
/// §10.4: A removed Legacy ID is stale_ref, not cdp_node_gone.
#[test]
fn c13_refusals_deliver_no_input() {
    use RefusalCode::*;

    run_with_issuer(
        config(),
        || {
            format!(
                "http://127.0.0.1:{}/",
                crate::common::serve(&[("/", HTML), ("/next", HTML)])
            )
        },
        |issuer| {
            let model = issuer.look();
            let id = model
                .ref_order
                .iter()
                .find(|node| node.name.as_deref() == Some("Foreign id"))
                .unwrap()
                .id;
            if issuer.legacy {
                let next = format!("{}/next", model.url.trim_end_matches('/'));
                assert_eq!(
                    issuer.engine.open(&next, false, deadline()).unwrap().url,
                    next
                );
            }
            id
        },
        |page, foreign| {
            let mut failures = Vec::new();
            let actual = refuse(
                page,
                &page.tab.clone(),
                Target::Id(foreign),
                click(),
                deadline(),
            )
            .0;
            let foreign_input = no_input(page);
            if actual != Some(StaleRef) || foreign_input != 0 {
                failures.push(format!("{}: expected StaleRef and zero input, got {actual:?} and {foreign_input} input events", if page.legacy { "Id from the previous document" } else { "Id issued by another engine" }));
            }
            let model = page.look();
            let tab = page.tab.clone();
            for (target, action, expected) in [
                (named("Nobody"), click(), LocateNotFound),
                (named("Duplicate"), click(), LocateAmbiguous),
                (
                    Target::Locate(Locator {
                        name: Some("Duplicate".into()),
                        nth: Some(3),
                        ..Locator::default()
                    }),
                    click(),
                    LocateNthOutOfRange,
                ),
                (
                    Target::Locate(Locator {
                        name: Some("Operate".into()),
                        scope: Some("Missing scope".into()),
                        ..Locator::default()
                    }),
                    click(),
                    LocateScopeNotFound,
                ),
                (named("Disabled"), click(), ElementDisabled),
                (named("Readonly"), fill(), ElementReadonly),
                (
                    named("Choice"),
                    Action::Select {
                        option: "Absent".into(),
                    },
                    CdpOptionUnavailable,
                ),
                (
                    named("Choice"),
                    Action::Select {
                        option: "Ambiguous".into(),
                    },
                    CdpOptionAmbiguous,
                ),
                (named("Operate"), Action::Click { count: 0 }, InvalidArgs),
                (Target::Id(NodeId(0)), click(), StaleRef),
                (Target::Page, click(), TargetKind),
                (Target::Css("[".into()), upload(), UploadCssInvalidSelector),
                (Target::Css("#no-match".into()), upload(), UploadCssNoMatch),
                (
                    Target::Css("input[type=file]".into()),
                    upload(),
                    UploadCssMultipleMatches,
                ),
                (
                    Target::Css("#operate".into()),
                    upload(),
                    UploadCssNotFileInput,
                ),
            ] {
                let actual = refuse(page, &tab, target.clone(), action.clone(), deadline()).0;
                if actual != Some(expected) {
                    failures.push(format!(
                        "{target:?} {action:?}: expected {expected:?}, got {actual:?}"
                    ));
                }
            }
            let elapsed = Deadline::after(1).unwrap();
            while !elapsed.is_expired() {
                thread::sleep(Duration::from_millis(1));
            }
            let actual = refuse(page, &tab, named("Operate"), click(), elapsed).0;
            if actual != Some(DeadlineBeforeSend) {
                failures.push(format!(
                    "expired before send: expected DeadlineBeforeSend, got {actual:?}"
                ));
            }
            let id = model
                .ref_order
                .iter()
                .find(|node| node.name.as_deref() == Some("Operate"))
                .unwrap()
                .id;
            page.eval("document.querySelector('#operate').remove()");
            assert!(!page.look().ref_order.iter().any(|node| node.id == id));
            let actual = refuse(page, &tab, Target::Id(id), click(), deadline()).0;
            let input = no_input(page);
            let expected = if page.legacy { StaleRef } else { CdpNodeGone };
            if actual != Some(expected) || input != foreign_input {
                failures.push(format!(
                    "removed advertised Id: expected {expected:?} and no new input; got {actual:?}, input counter {foreign_input} -> {input}"
                ));
            }
            if input != 0 {
                failures.push(format!("refusal probes caused {input} input events"));
            }
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        },
    );
}

fn accepts(action: &Action, target: &Target) -> bool {
    match action {
        Action::Press {
            in_target: false, ..
        } => matches!(target, Target::Page),
        Action::Upload { .. } => {
            matches!(target, Target::Id(_) | Target::Locate(_) | Target::Css(_))
        }
        Action::Scroll(_) => matches!(
            target,
            Target::Id(_) | Target::Locate(_) | Target::Page | Target::Block(_)
        ),
        Action::Click { .. }
        | Action::Fill { .. }
        | Action::Type { .. }
        | Action::Append { .. }
        | Action::Select { .. }
        | Action::SetChecked(_)
        | Action::Press {
            in_target: true, ..
        }
        | Action::Focus
        | Action::Hover => matches!(target, Target::Id(_) | Target::Locate(_)),
    }
}

/// §10.4: Legacy increments the version even when the page is unchanged.
#[test]
fn target_kind_disallowed_matrix_sends_no_input_or_mutation() {
    run(&[("/", HTML)], config(), |page| {
        let before = page.look();
        let tab = page.tab.clone();
        let id = before
            .ref_order
            .iter()
            .find(|node| node.name.as_deref() == Some("Operate"))
            .unwrap()
            .id;
        let actions = [
            click(),
            fill(),
            Action::Type { text: "B".into() },
            Action::Append { text: "C".into() },
            Action::Select {
                option: "One".into(),
            },
            Action::SetChecked(true),
            Action::Press {
                key: "Enter".into(),
                in_target: false,
            },
            Action::Press {
                key: "Enter".into(),
                in_target: true,
            },
            Action::Focus,
            Action::Hover,
            Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 }),
            upload(),
        ];
        let targets = [
            Target::Id(id),
            named("Operate"),
            Target::Page,
            Target::Css("#upload".into()),
            Target::Block("Exact panel".into()),
        ];
        let mut failures = Vec::new();
        for action in &actions {
            for target in &targets {
                if !accepts(action, target) {
                    let actual = refuse(page, &tab, target.clone(), action.clone(), deadline()).0;
                    if actual != Some(RefusalCode::TargetKind) {
                        failures.push(format!(
                            "{action:?} {target:?}: expected TargetKind, got {actual:?}"
                        ));
                    }
                }
            }
        }
        let input = no_input(page);
        let after = page.look();
        if input != 0 {
            failures.push(format!("refusals caused {input} input events"));
        }
        if page.legacy {
            if after.version <= before.version {
                failures.push(format!(
                    "Legacy version did not increase across looks: {} -> {}",
                    before.version, after.version
                ));
            }
            let unchanged = page.look().version;
            if unchanged <= after.version {
                failures.push(format!(
                    "Legacy version did not increase on an unchanged page: {} -> {unchanged}",
                    after.version
                ));
            }
        } else if before.version != after.version {
            failures.push(format!(
                "version changed across refusals: {} -> {}",
                before.version, after.version
            ));
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

#[test]
fn target_block_exact_label_and_scroll_directions() {
    run(&[("/", HTML)], config(), |page| {
        page.look();
        let tab = page.tab.clone();
        let scroll = Action::Scroll(ScrollTo::By { dx: 0.0, dy: 45.0 });
        let panel = Target::Block("Exact panel".into());
        page.act(panel.clone(), scroll.clone());
        assert!(
            page.eval("document.querySelector('#scrollbox').scrollTop")
                .as_f64()
                .unwrap()
                > 0.0
        );
        let missing = refuse(
            page,
            &tab,
            Target::Block("exact panel".into()),
            scroll.clone(),
            deadline(),
        );
        let ambiguous = refuse(
            page,
            &tab,
            Target::Block("Duplicate panel".into()),
            scroll,
            deadline(),
        );
        assert_eq!(missing, (Some(RefusalCode::LocateNotFound), 0));
        assert_eq!(ambiguous, (Some(RefusalCode::LocateAmbiguous), 2));
        let mut failures = Vec::new();
        for (axis, dx, dy, marker) in [
            ("scrollLeft", 160.0, 0.0, "Horizontal marker"),
            ("scrollTop", 0.0, 160.0, "Vertical marker"),
        ] {
            let position = format!("document.querySelector('#scrollbox').{axis}");
            page.eval(&format!("window.directionMarker = [...document.querySelectorAll('#scrollbox p')].find(p => p.textContent === '{marker}'); window.originMarker = document.querySelector('#scrollbox p'); document.querySelector('#scrollbox').onscroll = () => {{ const value = {position}; directionMarker.hidden = value < 160; originMarker.hidden = value > 160; }};"));
            page.eval("document.querySelector('#scrollbox').scrollTo(0, 0)");
            for until in [true, false] {
                for sign in [1.0, -1.0] {
                    let start = if sign > 0.0 { 0 } else { 1000 };
                    page.eval(&format!("{position} = {start}; directionMarker.hidden = {sign} > 0; originMarker.hidden = {sign} < 0;"));
                    let before = page.eval(&position).as_f64().unwrap();
                    let (dx, dy) = (dx * sign, dy * sign);
                    let action = if until {
                        ScrollTo::Until {
                            text: if sign > 0.0 { marker } else { "Origin marker" }.into(),
                            dx,
                            dy,
                        }
                    } else {
                        ScrollTo::End { dx, dy }
                    };
                    page.act(panel.clone(), Action::Scroll(action.clone()));
                    let after = page.eval(&position).as_f64().unwrap();
                    if (after - before) * sign <= 0.0 {
                        failures.push(format!("{axis}, {action:?}: {before} -> {after}"));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
