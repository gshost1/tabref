use tabref_core::contract::{Block, BlockKind, Control, PageModel, StableKey};

use super::*;

pub(super) fn button(id: u64, name: impl Into<String>) -> Item {
    Item::Control(Control {
        id: NodeId(id),
        stable: StableKey {
            key: format!("test:{id}"),
            ambiguous: false,
        },
        role: "button".into(),
        name: name.into(),
        href: None,
        value: None,
        states: vec![],
        options: vec![],
        clickable: true,
        addressable: true,
    })
}

pub(super) fn block(id: u64, kind: BlockKind, label: Option<&str>, items: Vec<Item>) -> Block {
    Block {
        id: NodeId(id),
        kind,
        items,
        key: None,
        label: label.map(str::to_owned),
        stable: None,
        rows_below: None,
    }
}

pub(super) fn look(items: Vec<Item>, records: Vec<Change>) -> Look {
    Look {
        model: PageModel {
            tab: "tab".into(),
            version: 2,
            url: "https://fixture.test/".into(),
            title: "Fixture".into(),
            body: block(1, BlockKind::Generic, None, items),
            dialogs: block(2, BlockKind::Dialogs, None, vec![]),
            ref_order: vec![],
            frames: Default::default(),
            truncated: None,
        },
        since: Some(Since::Changes(tabref_core::contract::ChangeSet {
            from: 1,
            to: 2,
            navigated: false,
            overflow: false,
            coverage: Default::default(),
            churn: vec![],
            records,
        })),
    }
}

pub(super) fn render(look: &Look) -> (Vec<String>, RefBook) {
    let Some(Since::Changes(changes)) = &look.since else {
        panic!("expected a delta");
    };
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let update = render_delta(
        Delta {
            look,
            since: None,
            before: None,
            cursor: Some(&cursor),
            receipt_target: None,
        },
        &mut refs,
    );
    (update.lines, refs)
}

fn control_in(block: &Block, id: NodeId) -> Option<&Control> {
    block.items.iter().find_map(|item| match item {
        Item::Control(control) if control.id == id => Some(control),
        Item::Block(child) => control_in(child, id),
        _ => None,
    })
}

fn assert_printed_refs_resolve(lines: &[String], refs: &RefBook, model: &PageModel) {
    for line in lines {
        let bytes = line.as_bytes();
        let mut at = 0;
        while at + 2 < bytes.len() {
            let unescaped = at == 0 || bytes[at - 1] != b'\\';
            if unescaped && bytes[at] == b'[' && bytes[at + 1] == b'e' {
                let digits = at + 2;
                let mut end = digits;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                if end > digits {
                    let reference = &line[at + 1..end];
                    let close = line[end..].find(']').map_or(end, |extra| end + extra + 1);
                    let token = &line[at..close];
                    let id = refs.resolve(&model.tab, reference).unwrap_or_else(|error| {
                        panic!("{reference} in {token:?} does not resolve: {error}")
                    });
                    let control = control_in(&model.body, id)
                        .or_else(|| control_in(&model.dialogs, id))
                        .unwrap_or_else(|| panic!("{reference} resolved outside the model"));
                    assert!(
                        token.contains(control.role.as_str()) && token.contains(&control.name),
                        "{token:?} resolves to {} {:?}",
                        id.0,
                        control.name
                    );
                    at = end;
                    continue;
                }
            }
            at += 1;
        }
    }
}

fn reorder_records(parent: u64, ids: &[u64]) -> Vec<Change> {
    ids.iter()
        .map(|id| Change::Moved {
            id: NodeId(*id),
            parent: NodeId(parent),
            after: None,
        })
        .collect()
}

fn sorted_list() -> Block {
    block(
        100,
        BlockKind::List,
        Some("Sorted"),
        vec![
            button(101, "Xray"),
            button(102, "Yank"),
            button(103, "Zulu"),
        ],
    )
}

#[test]
fn refs_in_an_exempt_reorder_after_cut_adds_resolve_to_the_controls_they_name() {
    let added: Vec<_> = (1..=13)
        .map(|n| button(10 + n, format!("Added {n}")))
        .collect();
    let sorted = sorted_list();
    let mut items = added.clone();
    items.push(Item::Block(sorted));
    let mut records: Vec<_> = added
        .into_iter()
        .map(|item| Change::Added {
            parent: NodeId(1),
            after: None,
            item,
        })
        .collect();
    records.extend(reorder_records(100, &[101, 102]));
    let look = look(items, records);
    let (lines, refs) = render(&look);
    assert!(lines.iter().any(|line| line.contains("reordered")));
    assert!(lines.iter().any(|line| line.contains("more change")));
    assert_printed_refs_resolve(&lines, &refs, &look.model);
}

#[test]
fn refs_after_a_block_cut_mid_way_resolve_to_the_controls_they_name() {
    let region = block(
        200,
        BlockKind::Landmark("region".into()),
        Some("Notes"),
        (1..=60)
            .map(|n| {
                button(
                    200 + n,
                    format!("Panel action {n:02} with a long descriptive name"),
                )
            })
            .collect(),
    );
    let sorted = sorted_list();
    let items = vec![Item::Block(region.clone()), Item::Block(sorted)];
    let mut records = vec![Change::Added {
        parent: NodeId(1),
        after: None,
        item: Item::Block(region),
    }];
    records.extend(reorder_records(100, &[101, 102]));
    let look = look(items, records);
    let (lines, refs) = render(&look);
    assert!(lines[0].starts_with("+ region \"Notes\":\n"), "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("reordered")));
    assert_printed_refs_resolve(&lines, &refs, &look.model);
}

#[test]
fn refs_in_the_p6c_shape_resolve_to_the_controls_they_name() {
    let added: Vec<_> = (1..=35)
        .map(|n| button(300 + n, format!("P6c added {n}")))
        .collect();
    let sorted = sorted_list();
    let mut items = added.clone();
    items.push(Item::Block(sorted));
    items.push(Item::Text {
        id: NodeId(900),
        text: "padding ".repeat(2_000),
    });
    let mut records: Vec<_> = added
        .into_iter()
        .map(|item| Change::Added {
            parent: NodeId(1),
            after: None,
            item,
        })
        .collect();
    records.extend(reorder_records(100, &[101, 102, 103]));
    let look = look(items, records);
    let (lines, refs) = render(&look);
    assert!(lines.iter().any(|line| line.contains("reordered")));
    assert!(lines.iter().any(|line| line.contains("23 added")));
    assert_printed_refs_resolve(&lines, &refs, &look.model);
}

#[test]
fn a_block_header_is_dropped_when_no_item_row_fits() {
    let texts: Vec<_> = (1..=11)
        .map(|n| Item::Text {
            id: NodeId(500 + n),
            text: format!("new {n}"),
        })
        .collect();
    let region = block(
        600,
        BlockKind::Landmark("region".into()),
        Some("Notes"),
        vec![
            button(601, "Only action with a long descriptive name"),
            button(602, "Second action with a long descriptive name"),
        ],
    );
    let mut items = texts;
    items.push(Item::Block(region.clone()));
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
        item: Item::Block(region),
    });
    let look = look(items, records);
    let (lines, _) = render(&look);
    assert!(
        !lines.contains(&"+ region \"Notes\":".to_owned()),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("1 added")),
        "{lines:?}"
    );
}

#[test]
fn revealed_panel_counts_indented_rows_and_keeps_only_printed_refs() {
    let mut look = fixture(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/golden/0.3/reply/a8-added-block.json"
    )));
    let Item::Block(example) = &look.model.body.items[0] else {
        panic!("expected an added block");
    };
    let Item::Control(example) = &example.items[0] else {
        panic!("expected a button");
    };
    let panel = Item::Block(Block {
        id: NodeId(100),
        kind: BlockKind::Landmark("region".into()),
        label: Some("Details".into()),
        items: (1..=30)
            .map(|n| {
                let mut button = example.clone();
                button.id = NodeId(100 + n);
                button.name = format!("Review the details of the selected order {n:02}");
                Item::Control(button)
            })
            .collect(),
        key: None,
        stable: None,
        rows_below: None,
    });
    look.model.body.items = vec![panel.clone()];
    let Some(Since::Changes(changes)) = &mut look.since else {
        panic!("expected a delta");
    };
    changes.records = vec![Change::Added {
        parent: look.model.body.id,
        after: None,
        item: panel,
    }];
    for n in 1..=5 {
        let id = NodeId(200 + n);
        let new = format!("updated {n}");
        look.model.body.items.push(Item::Text {
            id,
            text: new.clone(),
        });
        changes.records.push(Change::Text {
            id,
            old: format!("old {n}"),
            new,
        });
    }
    changes.churn = vec![NodeId(201)];
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let update = render_delta(
        Delta {
            look: &look,
            since: None,
            before: None,
            cursor: Some(&cursor),
            receipt_target: None,
        },
        &mut refs,
    );
    let output = update.lines.join("\n");
    let rows: Vec<_> = output.lines().collect();
    assert_eq!(rows.len(), 14);
    assert_eq!(rows[0], "+ region \"Details\":");
    assert!(rows[11].starts_with("  [e11 button "));
    assert_eq!(rows[12], "… 6 more changes (5 text, 1 added): tabref see");
    assert_eq!(rows[13], "~ also changing on its own: 1 place (not listed)");
    assert_eq!(
        update.cursor.shown.ids,
        (100..=111).map(NodeId).collect::<Vec<_>>()
    );
    assert_eq!(refs.number(&look.model.tab, NodeId(112)), None);
}

#[test]
fn url_and_churn_survive_a_full_row_budget() {
    for total in [12, 13] {
        let mut look = fixture(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/0.3/reply/a9-line-cap.json"
        )));
        let Some(Since::Changes(changes)) = &mut look.since else {
            panic!("expected a delta");
        };
        changes.records.truncate(total);
        changes.records.push(Change::Url {
            old: "https://fixture.test/cart?step=1".into(),
            new: "https://fixture.test/cart?step=2".into(),
        });
        changes.churn = vec![look.model.body.id];
        let cursor = Cursor {
            version: changes.from,
            shown: Shown::default(),
        };
        let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
        let output = render_delta(
            Delta {
                look: &look,
                since: None,
                before: None,
                cursor: Some(&cursor),
                receipt_target: None,
            },
            &mut refs,
        );
        assert_eq!(output.lines[12], "~ -> /cart?step=2");
        let churn = "~ also changing on its own: 1 place (not listed)";
        let expected = if total == 12 {
            vec![churn]
        } else {
            vec!["… 1 more change (1 text): tabref see", churn]
        };
        assert_eq!(&output.lines[13..], expected);
    }
}
