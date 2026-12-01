use serde_json::json;
use tabref_core::DeliverySemantics;
use tabref_core::contract::legacy::{LegacyChecked, PageChanges, SettleOutcome};

use super::*;

const WORDS: RefWords<'static> = RefWords {
    subject: r#"@s1:e4 button "Save {ref}""#,
    bare_ref: "e4",
};

#[test]
fn substitutes_refusal_placeholders_without_interpreting_label_text() {
    let original = AppError::invalid_args("{subject}: {ref}; retry {ref}")
        .with_details(json!({ "kind": "refusal", "captured": "{ref}" }));
    let expected = AppError {
        message: r#"@s1:e4 button "Save {ref}": e4; retry e4"#.to_owned(),
        ..original.clone()
    };
    assert_eq!(error_for_target(original.clone(), Some(WORDS)), expected);
    assert_eq!(error_for_target(original.clone(), None), original);
}

#[test]
fn formats_report_error_without_changing_delivery() {
    let error = AppError::internal("{subject} disappeared")
        .with_disposition(DeliverySemantics::delivered_unverified());
    let result = watched_receipt(
        LegacyReport {
            error: Some(error.clone()),
            ..LegacyReport::default()
        },
        Vec::new(),
        Some(WORDS),
    );
    assert_eq!(
        result.err(),
        Some(AppError {
            message: format!("{} disappeared", WORDS.subject),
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
    let receipt = watched_receipt(report.clone(), Vec::new(), None).unwrap();
    assert_eq!(receipt.effects.settled, report.settle);
    assert_eq!(receipt.effects.new_tab, report.new_tab);
    assert_eq!(receipt.effects.url_before, report.url_before);
    assert_eq!(receipt.effects.page, None);
    assert_eq!(receipt.late, report.late);
    assert_eq!(receipt.known, HashSet::from(["t1".into(), "t2".into()]));
    let report = LegacyReport {
        page: Some(PageChanges::default()),
        ..report
    };
    assert_eq!(
        watched_receipt(report, Vec::new(), None)
            .unwrap()
            .effects
            .page,
        Some(PageChanges::default())
    );
}

#[test]
fn maps_pointer_and_checked_fields_to_02_data() {
    let mut report = LegacyReport {
        point: Some((12.5, 18.0)),
        checked: Some(LegacyChecked {
            state: "unchecked".into(),
            already: true,
        }),
        ..LegacyReport::default()
    };
    assert_eq!(
        pointer_data(&report, "double-click", "Save", Some(2)),
        Some(json!({"action":"double-click","target":"Save","point":[12.5,18.0],"count":2}))
    );
    assert_eq!(
        pointer_data(&report, "hover", "Save", None),
        Some(json!({"action":"hover","target":"Save","point":[12.5,18.0]}))
    );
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
    let capped = LegacyScrollHead {
        capped: true,
        ..head
    };
    assert_eq!(
        scroll_loop_data(&capped, 60.0, Some("time cap (8 s or session deadline)")),
        json!({
            "steps":3,"found":false,"cap":"time cap (8 s or session deadline)",
            "end_confirmed":false,"total_px":180.0
        })
    );
}
