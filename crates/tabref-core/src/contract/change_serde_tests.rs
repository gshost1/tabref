use super::*;

#[test]
fn every_change_and_item_variant_round_trips() {
    let line_break = Item::Break { id: NodeId(6) };
    let control = Item::Control(control(5));
    let text = text(4, "hello");
    let nested = Item::Block(block(3, BlockKind::Paragraph, vec![text.clone()]));
    let outer = Item::Block(block(2, BlockKind::Dialog, vec![nested.clone()]));
    for item in [
        line_break.clone(),
        control,
        text.clone(),
        nested,
        outer.clone(),
    ] {
        round_trip(item);
    }
    for change in [
        Change::Added {
            parent: NodeId(1),
            after: Some(NodeId(6)),
            item: outer,
        },
        Change::Removed {
            id: NodeId(6),
            item: line_break,
        },
        Change::Moved {
            id: NodeId(4),
            parent: NodeId(3),
            after: None,
        },
        Change::Text {
            id: NodeId(4),
            old: "hello".into(),
            new: "hi".into(),
        },
        Change::Value {
            id: NodeId(5),
            old: Some("old".into()),
            new: None,
        },
        Change::States {
            id: NodeId(5),
            added: vec!["focused".into()],
            removed: vec!["disabled".into()],
        },
        Change::Replaced {
            id: NodeId(4),
            item: text,
        },
        Change::BlockMeta {
            id: NodeId(3),
            kind: BlockKind::Heading(2),
            key: None,
            label: None,
            stable: Some(stable()),
            rows_below: None,
        },
        Change::Meta {
            frames: frames(),
            truncated: Some(truncation()),
            ref_order: vec![],
        },
        Change::Title {
            old: "old".into(),
            new: "new".into(),
        },
        Change::Url {
            old: "https://example.test/old".into(),
            new: "https://example.test/new".into(),
        },
    ] {
        round_trip(change);
    }
}
