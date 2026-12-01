use serde_json::json;
use tabref_core::contract::legacy::{LegacyChecked, PageChanges, SettleOutcome};
use tabref_core::{AccessibilityNode, DeliverySemantics};

use super::*;
use crate::session::ref_target::append_fresh_candidate;

fn saved_ref() -> (RefId, RefEntry) {
    (
        RefId::new("s1", 4),
        RefEntry {
            role: "button".into(),
            name: Some("Save {ref}".into()),
            token: String::new(),
        },
    )
}

fn words<'a>(ref_id: &'a RefId, entry: &'a RefEntry) -> RefWords<'a> {
    RefWords {
        subject: r#"@s1:e4 button "Save {ref}""#,
        ref_id,
        entry,
    }
}

#[test]
fn substitutes_refusal_placeholders_without_interpreting_label_text() {
    let (ref_id, entry) = saved_ref();
    let original = AppError::invalid_args("{subject}: {ref}; retry {ref}")
        .with_details(json!({ "kind": "refusal", "captured": "{ref}" }));
    let expected = AppError {
        message: r#"@s1:e4 button "Save {ref}": @s1:e4; retry @s1:e4"#.to_owned(),
        ..original.clone()
    };
    assert_eq!(
        error_for_target(original.clone(), Some(words(&ref_id, &entry)), no_capture),
        expected
    );
    assert_eq!(
        error_for_target(original.clone(), None, no_capture),
        original
    );
}

fn no_capture(_: AppError, _: &RefId, _: &RefEntry) -> AppError {
    panic!("an error without the marker must not capture")
}

#[test]
fn stale_ref_matches_02_for_the_same_fresh_snapshot() {
    let (ref_id, entry) = saved_ref();
    let replacement: AccessibilityNode = serde_json::from_value(json!({
        "ref": "@s2:e7", "role": "button", "name": "Save {ref}"
    }))
    .unwrap();
    let missing = AccessibilityNode::default();
    let details = json!({ "kind": "cdp_node_drift" });
    for (tree, suffix) in [
        (&replacement, " (retry with it)"),
        (
            &missing,
            r#"; the page no longer shows button "Save {ref}""#,
        ),
    ] {
        let expected = append_fresh_candidate(
            AppError::stale_ref_because("@s1:e4 changed since its snapshot")
                .with_details(details.clone()),
            &ref_id,
            &entry,
            tree,
        );
        let actual = error_for_target(
            AppError::stale_ref_because("{ref} changed since its snapshot{fresh}")
                .with_details(details.clone()),
            Some(words(&ref_id, &entry)),
            |error, reference, entry| append_fresh_candidate(error, reference, entry, tree),
        );
        assert_eq!(actual, expected);
        assert!(
            actual
                .message
                .starts_with("@s1:e4 changed since its snapshot;")
        );
        assert!(actual.message.ends_with(suffix));
    }
}

#[test]
fn fresh_marker_limits_display_to_three_candidates_and_keeps_all_in_details() {
    let (ref_id, entry) = saved_ref();
    let children: Vec<_> = (1..=4)
        .map(|number| {
            json!({
                "ref": format!("@s2:e{number}"), "role": "button", "name": "Save {ref}"
            })
        })
        .collect();
    let tree = serde_json::from_value(json!({"role": "document", "children": children})).unwrap();
    let original = AppError::stale_ref_because("{ref} changed since its snapshot{fresh}")
        .with_details(json!({"kind": "cdp_node_drift"}))
        .with_suggestion("retry");
    let expected = append_fresh_candidate(
        AppError {
            message: "@s1:e4 changed since its snapshot".to_owned(),
            ..original.clone()
        },
        &ref_id,
        &entry,
        &tree,
    );
    let actual = error_for_target(
        original,
        Some(words(&ref_id, &entry)),
        |error, id, entry| append_fresh_candidate(error, id, entry, &tree),
    );
    assert_eq!(actual, expected);
    assert!(actual.message.contains("fresh candidates:"));
    assert!(!actual.message.contains("@s2:e4"));
    assert!(actual.suggestion.is_none());
    assert_eq!(
        actual.details.unwrap()["fresh"].as_array().unwrap().len(),
        4
    );
}

#[test]
fn failed_capture_preserves_the_direct_error_suggestion_and_details() {
    let (ref_id, entry) = saved_ref();
    let engine_error = AppError::stale_ref_because("The node no longer exists in the page{fresh}")
        .with_details(json!({"kind": "cdp_node_gone"}))
        .with_suggestion("retry");
    let direct = AppError {
        message: "The node no longer exists in the page".to_owned(),
        ..engine_error.clone()
    };
    let actual = error_for_target(engine_error, Some(words(&ref_id, &entry)), |error, _, _| {
        error
    });
    assert_eq!(actual, direct);
}

#[test]
fn an_unbound_ref_and_a_locator_error_keep_their_suggestions() {
    let (ref_id, entry) = saved_ref();
    assert_eq!(
        error_for_target(
            AppError::stale_ref("{ref}"),
            Some(words(&ref_id, &entry)),
            no_capture,
        ),
        AppError::stale_ref("@s1:e4"),
    );
    let locator =
        AppError::invalid_args(r#"no control named "Save {ref}""#).with_suggestion("try a ref");
    assert_eq!(error_for_target(locator.clone(), None, no_capture), locator);
}

#[test]
fn formats_report_error_without_changing_delivery() {
    let (ref_id, entry) = saved_ref();
    let words = words(&ref_id, &entry);
    let error = AppError::internal("{subject} disappeared")
        .with_disposition(DeliverySemantics::delivered_unverified());
    let result = watched_receipt(
        LegacyReport {
            error: Some(error.clone()),
            ..LegacyReport::default()
        },
        Vec::new(),
        |error| error_for_target(error, Some(words), no_capture),
    );
    assert_eq!(
        result.err(),
        Some(AppError {
            message: format!("{} disappeared", words.subject),
            ..error
        })
    );
}

#[test]
fn preserves_watched_effects_and_absent_page() {
    let report = LegacyReport {
        settle: SettleOutcome {
            navigated: true,
            dialogs: vec![json!({"type": "alert"})],
            ..SettleOutcome::default()
        },
        url_before: "https://example.test/first".into(),
        new_tab: Some("popup".into()),
        known: vec!["t1".into(), "t2".into(), "t1".into()],
        late: Some(LegacyLate::Failed {
            error: AppError::internal("page closed"),
        }),
        ..LegacyReport::default()
    };
    let receipt = watched_receipt(report.clone(), Vec::new(), std::convert::identity).unwrap();
    assert_eq!(receipt.effects.settled, report.settle);
    assert_eq!(receipt.effects.new_tab, report.new_tab);
    assert_eq!(receipt.effects.url_before, report.url_before);
    assert_eq!(receipt.effects.page, None);
    assert!(receipt.effects.main_frame.is_empty());
    assert_eq!(receipt.late, report.late);
    assert_eq!(receipt.known, HashSet::from(["t1".into(), "t2".into()]));
    let report = LegacyReport {
        page: Some(PageChanges::default()),
        ..report
    };
    assert_eq!(
        watched_receipt(report, Vec::new(), std::convert::identity)
            .unwrap()
            .effects
            .page,
        Some(PageChanges::default())
    );
}

#[test]
fn pointer_data_matches_02_bytes() {
    let point = Point { x: 472.0, y: 58.0 };
    let report = LegacyReport {
        point: Some((point.x, point.y)),
        ..LegacyReport::default()
    };
    for (verb, expected) in [
        ("click", click_data("click", "Save", &point, 1)),
        (
            "double-click",
            click_data("double-click", "Save", &point, 2),
        ),
        ("hover", hover_data("Save", &point)),
    ] {
        let actual = pointer_data(&report, verb, "Save").unwrap();
        assert_eq!(actual["point"], json!({"x":472.0,"y":58.0}));
        assert_eq!(
            serde_json::to_vec(&actual).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
    }
}

#[test]
fn maps_checked_fields_to_02_data() {
    let mut report = LegacyReport {
        checked: Some(LegacyChecked {
            state: "unchecked".into(),
            already: true,
        }),
        ..LegacyReport::default()
    };
    assert_eq!(
        checked(&report, "uncheck", "Enabled"),
        Some((
            "Enabled (already unchecked)".into(),
            json!({
                "action":"uncheck","target":"Enabled","checked":false,"changed":false
            })
        ))
    );
    report.checked = Some(LegacyChecked {
        state: "checked".into(),
        already: false,
    });
    assert_eq!(
        checked(&report, "check", "Enabled"),
        Some((
            "Enabled".into(),
            json!({
                "action":"check","target":"Enabled","checked":true,"changed":true
            })
        ))
    );
}

#[test]
fn reports_background_focus_only_for_foreign_browsers() {
    let report = LegacyReport {
        readback: Some(LegacyReadback::Focus { kept: false }),
        focus_background: true,
        ..LegacyReport::default()
    };
    for launched in [false, true] {
        let (summary, data) = focus(&report, "Name", launched).unwrap();
        assert!(summary.starts_with("Name (the page moved the focus away)"));
        assert_eq!(summary.contains("the tab is in the background"), !launched);
        assert_eq!(
            data,
            json!({
                "action":"focus","target":"Name","focused":false,"background":!launched
            })
        );
    }
}

#[test]
fn reports_scroll_end_only_when_not_capped() {
    let head = LegacyScrollHead {
        steps: 3,
        found: false,
        capped: false,
        end_confirmed: true,
    };
    assert_eq!(
        scroll_loop_data(&head, 60.0, None),
        json!({
            "steps":3,"found":false,"cap":null,"end_confirmed":true,"total_px":180.0,"stop_reason":"end"
        })
    );
    assert_eq!(
        serde_json::to_vec(&scroll_loop_data(&head, 60.0, Some("time cap (8 s or session deadline)"))).unwrap(),
        br#"{"cap":"time cap (8 s or session deadline)","end_confirmed":false,"found":false,"steps":3,"total_px":180.0}"#
    );
}
