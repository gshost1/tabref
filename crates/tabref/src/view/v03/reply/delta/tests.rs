use std::collections::HashMap;

use tabref_core::contract::{BlockKind, Change, Item, Look, NodeId, Since};

use super::super::{Cursor, CutRegion, Shown};
use super::{Delta, Kind, Line, RefBook, cap, render_delta, render_view_reply};

#[path = "cap_tests.rs"]
mod cap_tests;
#[path = "collision_tests.rs"]
mod collision_tests;

#[path = "title_tests.rs"]
mod title_tests;

fn fixture(source: &str) -> Look {
    let mut fixture: serde_json::Value = serde_json::from_str(source).unwrap();
    serde_json::from_value(fixture["look"].take()).unwrap()
}

#[test]
fn duplicate_label_changes_are_not_in_parts_not_shown() {
    let mut look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a8-reorder.json"
    )));
    let Item::Block(list) = &look.model.body.items[0] else {
        panic!("the reorder fixture requires a list")
    };
    let mut button = serde_json::from_value::<Item>(serde_json::json!({
        "control": {
            "id": 102, "stable": {"key": "follow", "ambiguous": false},
            "role": "button", "name": "Follow", "states": [], "options": [],
            "clickable": true, "addressable": true
        }
    }))
    .unwrap();
    let label = |text: &str| Item::Text {
        id: NodeId(101),
        text: text.into(),
    };
    look.model.body.items = vec![label("Follow"), button.clone(), Item::Block(list.clone())];
    let mut before = look.model.clone();
    let Some(Since::Changes(changes)) = &mut look.since else {
        panic!("the reorder fixture requires changes")
    };
    before.version = changes.from;
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let shown = render_view_reply(&before, &Default::default(), &[], &mut refs);
    assert!(shown.lines.iter().any(|line| line == "[e1 button Follow]"));
    assert!(shown.cursor.shown.ids.contains(&NodeId(101)));
    let Item::Control(control) = &mut button else {
        unreachable!()
    };
    control.name = "Following".into();
    look.model.body.items[0] = label("Following");
    look.model.body.items[1] = button.clone();
    changes.records = vec![
        Change::Text {
            id: NodeId(101),
            old: "Follow".into(),
            new: "Following".into(),
        },
        Change::Replaced {
            id: NodeId(102),
            item: button,
        },
    ];
    let update = render_delta(
        Delta {
            look: &look,
            since: None,
            before: Some(&before),
            cursor: Some(&shown.cursor),
            receipt_target: None,
        },
        &mut refs,
    );
    assert!(
        update
            .lines
            .iter()
            .any(|line| line == "~ \"Follow\" -> \"Following\""),
        "{:?}",
        update.lines
    );
    assert!(
        update
            .lines
            .iter()
            .all(|line| !line.contains("parts not shown")),
        "{:?}",
        update.lines
    );
}

#[test]
fn select_delta_omits_options_but_the_view_keeps_them() {
    let mut source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a71-select.json"
    )))
    .unwrap();
    let mut look: Look = serde_json::from_value(source["look"].take()).unwrap();
    let Item::Control(control) = &mut look.model.body.items[0] else {
        panic!("the select fixture requires a target control");
    };
    assert!(!control.options.is_empty());
    control.value = Some("L".into());
    let id = control.id;
    let mut since: Since = serde_json::from_value(source["outcome"]["changes"].take()).unwrap();
    let Since::Changes(changes) = &mut since else {
        panic!("the select fixture requires changes");
    };
    changes.records = vec![Change::Value {
        id,
        old: Some("M".into()),
        new: Some("L".into()),
    }];
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let mut refs = RefBook::memory(&look.model.tab, 9, HashMap::new());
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
    assert_eq!(
        update.lines,
        ["~ [e9 select Size = \"L\" (focused)] was \"M\""]
    );
    let view = render_view_reply(&look.model, &Default::default(), &[], &mut refs);
    assert!(
        view.lines
            .iter()
            .any(|line| line.contains("options: S | M"))
    );
}

#[test]
fn delta_cap_summarizes_the_thirteenth_change_and_keeps_exempt_lines() {
    let changes = (1..=13).map(|n| Line::change(format!("~ change {n}"), vec![], 1, Kind::Text));
    let dialog = format!(
        "opened dialog \"Sign in\":\n  {}",
        "dialog body ".repeat(90)
    );
    let reorder = "~ list reordered: 2 of 3 items moved; now first: A, B, C";
    let output = cap(changes
        .chain([
            Line::uncapped(dialog.clone(), vec![]),
            Line::uncapped("closed dialog \"Sign in\"".into(), vec![]),
            Line::uncapped(reorder.into(), vec![]),
        ])
        .collect())
    .into_iter()
    .map(|line| line.text)
    .collect::<Vec<_>>();
    assert_eq!(output[11], "~ change 12");
    assert_eq!(
        &output[12..],
        &[
            dialog,
            "closed dialog \"Sign in\"".into(),
            reorder.into(),
            "… 1 more change (1 text): tabref see".into()
        ]
    );
}

#[test]
fn delta_cap_accepts_800_characters_and_summarizes_801() {
    for width in [800, 801] {
        let text = format!("+ {}", "é".repeat(width - 3));
        let capped = cap(vec![Line::change(text.clone(), vec![], 1, Kind::Added)]);
        assert_eq!(capped.len(), 1);
        assert_eq!(
            capped[0].text,
            if width == 800 {
                text
            } else {
                "… 1 more change (1 added): tabref see".into()
            }
        );
    }
}

#[test]
fn delta_at_sixty_one_percent_stays_a_capped_delta_unless_overflowed() {
    let mut look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a9-line-cap.json"
    )));
    let Some(Since::Changes(changes)) = &mut look.since else {
        panic!("the line cap fixture requires changes")
    };
    changes.records.truncate(13);
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    look.model.body.items.truncate(13);
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let Some(Since::Changes(changes)) = &look.since else {
        unreachable!()
    };
    let input = |look| Delta {
        look,
        since: None,
        before: None,
        cursor: Some(&cursor),
        receipt_target: None,
    };
    let delta_chars: usize = super::records(&input(&look), changes, &cursor, &mut refs)
        .iter()
        .map(|line| line.text.chars().count() + 1)
        .sum();
    let view_chars = |look: &Look, refs: &mut RefBook| -> usize {
        render_view_reply(&look.model, &Default::default(), &[], refs)
            .lines
            .iter()
            .map(|line| line.chars().count() + 1)
            .sum()
    };
    let target = delta_chars * 100 / 61;
    let padding = target - view_chars(&look, &mut refs) - 1;
    look.model.body.items.push(Item::Text {
        id: NodeId(103),
        text: "x".repeat(padding),
    });
    assert_eq!(delta_chars * 100 / view_chars(&look, &mut refs), 61);
    let render = |look: &Look, refs: &mut RefBook| {
        render_delta(
            Delta {
                look,
                since: None,
                before: None,
                cursor: Some(&cursor),
                receipt_target: None,
            },
            refs,
        )
    };
    let update = render(&look, &mut refs);
    assert_eq!(update.lines.len(), 13);
    assert_eq!(
        update.lines.last().unwrap(),
        "… 1 more change (1 text): tabref see"
    );
    let Some(Since::Changes(changes)) = &mut look.since else {
        unreachable!()
    };
    changes.overflow = true;
    assert_eq!(
        render(&look, &mut refs).lines[0],
        "too many changes: full view"
    );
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
    let summary = update.lines.iter().rev().nth(1).unwrap();
    assert!(summary.starts_with("… ") && summary.contains("more changes"));
    assert!(!summary.contains("changed"));
}

#[test]
fn an_anonymous_added_block_keeps_a_first_item_row_that_fits() {
    let texts: Vec<_> = (1..=11)
        .map(|n| Item::Text {
            id: NodeId(500 + n),
            text: format!("new {n}"),
        })
        .collect();
    let anonymous = cap_tests::block(
        600,
        BlockKind::Generic,
        None,
        vec![
            cap_tests::button(601, "First action with a long descriptive name"),
            cap_tests::button(602, "Second action with a long descriptive name"),
        ],
    );
    let mut items = texts;
    items.push(Item::Block(anonymous.clone()));
    let mut records: Vec<_> = (1..=11)
        .map(|n| Change::Text {
            id: NodeId(500 + n),
            old: format!("old {n}"),
            new: format!("new {n}"),
        })
        .collect();
    records.push(Change::Added {
        parent: NodeId(1),
        after: None,
        item: Item::Block(anonymous),
    });
    let look = cap_tests::look(items, records);
    let (lines, _) = cap_tests::render(&look);
    let row = lines
        .iter()
        .position(|line| line.contains("First action with a long descriptive name"));
    let summary = lines.iter().position(|line| line.contains("1 added"));
    assert!(row.is_some(), "{lines:?}");
    assert!(row < summary, "{lines:?}");
}
