use super::apply_rejection_tests::assert_error;
use super::test_model::*;
use super::{ApplyErrorReason::*, *};

#[test]
fn replays_fields_and_meta() {
    let before = model();
    let refs = vec![RefNode {
        id: NodeId(5),
        role: "textfield".into(),
        name: Some("Search".into()),
    }];
    let records = vec![
        Change::Title {
            old: before.title.clone(),
            new: "new".into(),
        },
        Change::Url {
            old: before.url.clone(),
            new: "https://example.test/new".into(),
        },
        Change::BlockMeta {
            id: NodeId(3),
            kind: BlockKind::Heading(2),
            key: Some("key".into()),
            label: Some("heading".into()),
            stable: Some(stable()),
        },
        Change::Text {
            id: NodeId(4),
            old: "hello".into(),
            new: "goodbye".into(),
        },
        Change::Value {
            id: NodeId(5),
            old: Some("previous".into()),
            new: None,
        },
        Change::States {
            id: NodeId(5),
            added: vec!["disabled".into()],
            removed: vec!["focused".into()],
        },
        Change::Meta {
            frames: frames(),
            truncated: Some(truncation()),
            ref_order: refs.clone(),
        },
    ];
    let mut expected = before.clone();
    expected.version = 3;
    expected.title = "new".into();
    expected.url = "https://example.test/new".into();
    expected.frames = frames();
    expected.truncated = Some(truncation());
    expected.ref_order = refs;
    let mut heading = block(3, BlockKind::Heading(2), vec![text(4, "goodbye")]);
    heading.key = Some("key".into());
    heading.label = Some("heading".into());
    heading.stable = Some(stable());
    let mut control = control(5);
    control.value = None;
    control.states = vec!["disabled".into(), "editable".into()];
    expected.body.items = vec![Item::Block(heading), Item::Control(control)];
    assert_eq!(apply(&before, &set(records)), Ok(expected));
    assert_eq!(before, model());
}

#[test]
fn moves_before_removal_and_after_adding_destination() {
    let before = model();
    let child = text(7, "new child");
    let destination = block(6, BlockKind::Dialog, vec![child.clone()]);
    let added = Change::Added {
        parent: NodeId(2),
        after: None,
        item: Item::Block(destination.clone()),
    };
    let moved = Change::Moved {
        id: NodeId(4),
        parent: NodeId(6),
        after: None,
    };
    let removed = Change::Removed {
        id: NodeId(3),
        item: Item::Block(block(3, BlockKind::Paragraph, vec![])),
    };
    let mut expected = before.clone();
    expected.version = 3;
    expected.body.items.remove(0);
    expected.dialogs.items.push(Item::Block(block(
        6,
        BlockKind::Dialog,
        vec![text(4, "hello"), child],
    )));
    let ordered = set(vec![added.clone(), moved.clone(), removed.clone()]);
    assert_eq!(check_order(&before, &expected, &ordered), Ok(()));
    assert_eq!(
        check_order(
            &before,
            &expected,
            &set(vec![removed.clone(), added.clone(), moved.clone()]),
        ),
        Err(ApplyError {
            index: Some(0),
            reason: OutOfOrder(NodeId(3)),
        })
    );
    assert_eq!(apply(&before, &ordered), Ok(expected));
    assert_error(
        vec![moved.clone(), added.clone(), removed],
        Some(0),
        MissingBlock(NodeId(6)),
    );
    assert_error(
        vec![
            added,
            moved,
            Change::Removed {
                id: NodeId(3),
                item: before.body.items[0].clone(),
            },
        ],
        Some(2),
        ItemMismatch(NodeId(3)),
    );
}

#[test]
fn inserts_a_state_before_an_existing_state() {
    let mut before = model();
    let mut control = control(5);
    control.states = vec!["disabled".into()];
    before.body.items[1] = Item::Control(control.clone());
    let mut expected = before.clone();
    expected.version = 3;
    control.states.insert(0, "focused".into());
    expected.body.items[1] = Item::Control(control);
    assert_eq!(
        apply(
            &before,
            &set(vec![Change::States {
                id: NodeId(5),
                added: vec!["focused".into()],
                removed: vec![],
            }])
        ),
        Ok(expected)
    );
}

#[test]
fn rejects_headers_after_other_records() {
    let edit = Change::Text {
        id: NodeId(4),
        old: "hello".into(),
        new: "new".into(),
    };
    for header in [
        Change::Title {
            old: "old".into(),
            new: "new".into(),
        },
        Change::Url {
            old: model().url,
            new: "https://example.test/new".into(),
        },
    ] {
        assert_error(vec![edit.clone(), header], Some(1), TitleOrUrlNotFirst);
    }
}

#[test]
fn checks_independent_order_using_old_removal_and_new_move_positions() {
    let before = model();
    let removal = Change::Removed {
        id: NodeId(4),
        item: text(4, "hello"),
    };
    let movement = Change::Moved {
        id: NodeId(5),
        parent: NodeId(1),
        after: None,
    };
    let canonical = set(vec![movement.clone(), removal.clone()]);
    let swapped = set(vec![removal, movement]);
    let after = apply(&before, &canonical).unwrap();
    assert_eq!(apply(&before, &swapped), Ok(after.clone()));
    assert_eq!(check_order(&before, &after, &canonical), Ok(()));
    assert_eq!(
        check_order(&before, &after, &swapped),
        Err(ApplyError {
            index: Some(0),
            reason: OutOfOrder(NodeId(4))
        })
    );
}

#[test]
fn checks_variant_order_for_records_at_the_same_position() {
    let before = model();
    let value = Change::Value {
        id: NodeId(5),
        old: Some("previous".into()),
        new: None,
    };
    let states = Change::States {
        id: NodeId(5),
        added: vec!["disabled".into()],
        removed: vec![],
    };
    let canonical = set(vec![value.clone(), states.clone()]);
    let after = apply(&before, &canonical).unwrap();
    assert_eq!(check_order(&before, &after, &canonical), Ok(()));
    assert_eq!(
        check_order(&before, &after, &set(vec![states, value])),
        Err(ApplyError {
            index: Some(0),
            reason: OutOfOrder(NodeId(5))
        })
    );
}

#[test]
fn adds_first_and_after_sibling_then_replaces_text_and_control() {
    let before = model();
    let first = Item::Break { id: NodeId(6) };
    let second = text(7, "second");
    let replacement = text(4, "replacement");
    let mut control = control(5);
    control.name = "New name".into();
    let control = Item::Control(control);
    let records = vec![
        Change::Added {
            parent: NodeId(1),
            after: None,
            item: first.clone(),
        },
        Change::Added {
            parent: NodeId(1),
            after: Some(NodeId(6)),
            item: second.clone(),
        },
        Change::Replaced {
            id: NodeId(4),
            item: replacement.clone(),
        },
        Change::Replaced {
            id: NodeId(5),
            item: control.clone(),
        },
    ];
    let mut expected = before.clone();
    expected.version = 3;
    expected.body.items = vec![
        first,
        second,
        Item::Block(block(3, BlockKind::Paragraph, vec![replacement])),
        control,
    ];
    assert_eq!(apply(&before, &set(records)), Ok(expected));
}

#[test]
fn same_parent_moves_use_the_current_siblings() {
    let result = apply(
        &model(),
        &set(vec![Change::Moved {
            id: NodeId(3),
            parent: NodeId(1),
            after: Some(NodeId(5)),
        }]),
    )
    .unwrap();
    assert_eq!(
        result.body.items.iter().map(Item::id).collect::<Vec<_>>(),
        [NodeId(5), NodeId(3)]
    );
}
