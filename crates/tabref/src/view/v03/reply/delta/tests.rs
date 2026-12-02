use std::collections::HashMap;

use tabref_core::contract::{Change, Item, Look, Since};

use super::super::{Cursor, CutRegion, Shown};
use super::{Delta, RefBook, render_delta};

fn fixture(source: &str) -> Look {
    let mut fixture: serde_json::Value = serde_json::from_str(source).unwrap();
    serde_json::from_value(fixture["look"].take()).unwrap()
}

#[test]
fn cursor_start_uses_same_tab_before_for_cut_order_only() {
    let look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a8-reorder.json"
    )));
    let mut before = look.model.clone();
    let Item::Block(list) = &mut before.body.items[0] else {
        panic!("the reorder fixture requires a list");
    };
    let first = list.items[0].id();
    let last = list.items[2].id();
    let shown = list.items[1].id();
    list.items.swap(1, 2);
    let cursor = Cursor {
        version: 1,
        shown: Shown {
            ids: vec![shown],
            cuts: vec![CutRegion {
                first,
                last,
                command: "tabref see --rows 2-".into(),
            }],
        },
    };
    let delta = Delta {
        look: &look,
        since: None,
        before: Some(&before),
        cursor: Some(&cursor),
        receipt_target: None,
    };
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let update = render_delta(delta, &mut refs);
    assert_eq!(update.lines.len(), 1);
    assert!(update.lines[0].contains("reordered: 2 of 3 items moved"));
}

#[test]
fn unrendered_meta_is_not_a_capped_change() {
    let mut look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a9-multi-kind-cap.json"
    )));
    let Some(Since::Changes(changes)) = &mut look.since else {
        panic!("the cap fixture requires changes");
    };
    changes.records.push(Change::Meta {
        frames: look.model.frames.clone(),
        truncated: look.model.truncated.clone(),
        ref_order: look.model.ref_order.clone(),
    });
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let delta = Delta {
        look: &look,
        since: None,
        before: None,
        cursor: Some(&cursor),
        receipt_target: None,
    };
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let update = render_delta(delta, &mut refs);
    let summary = update.lines.last().unwrap();
    assert!(summary.starts_with("… ") && summary.contains("more changes"));
    assert!(!summary.contains("changed"));
}

#[test]
fn title_delta_uses_untitled_for_empty_and_url_fallback_titles() {
    let mut look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a8-reorder.json"
    )));
    let url = "https://fixture.test/e.html?token=se%20cret%E2%9C%93&x=a%2Fb";
    look.model.url = url.into();
    let Some(Since::Changes(changes)) = &mut look.since else {
        panic!("the reorder fixture requires changes");
    };
    let fallback = "fixture.test/e.html?token=se cret✓&x=a%2Fb";
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let mut changes = changes.clone();
    for (old, new, expected) in [
        ("fixture.test", fallback, "~ title (untitled) -> (untitled)"),
        ("", "Cart", "~ title (untitled) -> \"Cart\""),
    ] {
        changes.records = vec![
            Change::Title {
                old: old.into(),
                new: new.into(),
            },
            Change::Url {
                old: "https://fixture.test/".into(),
                new: url.into(),
            },
        ];
        let since = Since::Changes(changes.clone());
        let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
        let update = render_delta(
            Delta {
                look: &look,
                since: Some(&since),
                before: None,
                cursor: Some(&cursor),
                receipt_target: None,
            },
            &mut refs,
        );
        assert!(
            update.lines.iter().any(|line| line == expected),
            "{:?}",
            update.lines
        );
    }
}
