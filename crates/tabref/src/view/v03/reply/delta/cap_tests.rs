use tabref_core::contract::{Block, BlockKind};

use super::*;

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
