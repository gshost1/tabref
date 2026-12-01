use super::test_model::*;
use super::{ApplyErrorReason::*, *};

#[test]
fn rejects_invalid_sets() {
    let before = model();
    for (set, reason) in [
        (
            ChangeSet {
                navigated: true,
                ..set(vec![])
            },
            Navigated,
        ),
        (
            ChangeSet {
                overflow: true,
                ..set(vec![])
            },
            Overflow,
        ),
        (
            ChangeSet {
                from: 2,
                ..set(vec![])
            },
            VersionMismatch { model: 1, from: 2 },
        ),
        (
            ChangeSet {
                to: 0,
                ..set(vec![])
            },
            VersionRegressed { from: 1, to: 0 },
        ),
        (
            ChangeSet {
                to: 1,
                ..set(vec![Change::Title {
                    old: "old".into(),
                    new: "new".into(),
                }])
            },
            RecordsWithoutVersionAdvance,
        ),
    ] {
        assert_eq!(
            apply(&before, &set),
            Err(ApplyError {
                index: None,
                reason
            })
        );
    }
    assert_eq!(
        apply(
            &before,
            &ChangeSet {
                to: 1,
                ..set(vec![])
            }
        ),
        Ok(before)
    );
}

#[test]
fn rejects_invalid_tree_edits() {
    let add = |item| Change::Added {
        parent: NodeId(1),
        after: None,
        item,
    };
    let added_block = Item::Block(block(6, BlockKind::Paragraph, vec![text(7, "new")]));
    for (records, index, reason) in [
        (vec![add(text(4, "duplicate"))], 0, DuplicateId(NodeId(4))),
        (
            vec![add(Item::Block(block(
                6,
                BlockKind::Paragraph,
                vec![text(7, "a"), text(7, "b")],
            )))],
            0,
            DuplicateId(NodeId(7)),
        ),
        (
            vec![
                Change::Removed {
                    id: NodeId(4),
                    item: text(4, "hello"),
                },
                add(text(4, "reused")),
            ],
            1,
            DuplicateId(NodeId(4)),
        ),
        (
            vec![
                add(added_block.clone()),
                Change::Added {
                    parent: NodeId(6),
                    after: None,
                    item: text(8, "separate"),
                },
            ],
            1,
            AddedOutsideSubtree(NodeId(6)),
        ),
        (
            vec![
                add(added_block),
                Change::Text {
                    id: NodeId(7),
                    old: "new".into(),
                    new: "edited".into(),
                },
            ],
            1,
            AddedNodeChanged(NodeId(7)),
        ),
        (
            vec![Change::Added {
                parent: NodeId(5),
                after: None,
                item: text(6, "x"),
            }],
            0,
            MissingBlock(NodeId(5)),
        ),
        (
            vec![Change::Added {
                parent: NodeId(1),
                after: Some(NodeId(4)),
                item: text(6, "x"),
            }],
            0,
            InvalidAnchor(NodeId(4)),
        ),
        (
            vec![Change::Moved {
                id: NodeId(99),
                parent: NodeId(1),
                after: None,
            }],
            0,
            MissingItem(NodeId(99)),
        ),
        (
            vec![Change::Moved {
                id: NodeId(3),
                parent: NodeId(3),
                after: None,
            }],
            0,
            MoveIntoSelf(NodeId(3)),
        ),
        (
            vec![Change::Removed {
                id: NodeId(4),
                item: text(4, "wrong"),
            }],
            0,
            ItemMismatch(NodeId(4)),
        ),
        (
            vec![Change::Replaced {
                id: NodeId(3),
                item: model().body.items[0].clone(),
            }],
            0,
            WrongItemKind(NodeId(3)),
        ),
        (
            vec![Change::Replaced {
                id: NodeId(4),
                item: text(99, "wrong"),
            }],
            0,
            ItemMismatch(NodeId(4)),
        ),
    ] {
        assert_error(records, Some(index), reason);
    }
}

#[test]
fn rejects_inconsistent_field_records() {
    for (record, reason) in [
        (
            Change::Text {
                id: NodeId(4),
                old: "wrong".into(),
                new: "new".into(),
            },
            TextMismatch(NodeId(4)),
        ),
        (
            Change::Value {
                id: NodeId(5),
                old: None,
                new: None,
            },
            ValueMismatch(NodeId(5)),
        ),
        (
            Change::Value {
                id: NodeId(4),
                old: None,
                new: None,
            },
            WrongItemKind(NodeId(4)),
        ),
        (
            Change::States {
                id: NodeId(5),
                added: vec![],
                removed: vec!["disabled".into()],
            },
            StateAbsent {
                id: NodeId(5),
                state: "disabled".into(),
            },
        ),
        (
            Change::States {
                id: NodeId(5),
                added: vec!["focused".into()],
                removed: vec![],
            },
            StateAlreadyPresent {
                id: NodeId(5),
                state: "focused".into(),
            },
        ),
        (
            Change::Title {
                old: "wrong".into(),
                new: "new".into(),
            },
            TitleMismatch,
        ),
        (
            Change::Url {
                old: "wrong".into(),
                new: "new".into(),
            },
            UrlMismatch,
        ),
    ] {
        assert_error(vec![record], Some(0), reason);
    }
    let meta = Change::Meta {
        frames: Frames::default(),
        truncated: None,
        ref_order: vec![],
    };
    assert_error(vec![meta.clone(), meta], Some(0), MetaNotLast);
}

#[test]
fn rejects_non_net_changes() {
    for (first, second, id) in [
        (
            Change::Text {
                id: NodeId(4),
                old: "hello".into(),
                new: "a".into(),
            },
            Change::Text {
                id: NodeId(4),
                old: "a".into(),
                new: "b".into(),
            },
            NodeId(4),
        ),
        (
            Change::Value {
                id: NodeId(5),
                old: Some("previous".into()),
                new: None,
            },
            Change::Value {
                id: NodeId(5),
                old: None,
                new: Some("new".into()),
            },
            NodeId(5),
        ),
        (
            Change::States {
                id: NodeId(5),
                added: vec!["disabled".into()],
                removed: vec![],
            },
            Change::States {
                id: NodeId(5),
                added: vec![],
                removed: vec!["disabled".into()],
            },
            NodeId(5),
        ),
        (
            Change::Replaced {
                id: NodeId(4),
                item: text(4, "a"),
            },
            Change::Replaced {
                id: NodeId(4),
                item: text(4, "b"),
            },
            NodeId(4),
        ),
        (
            Change::Added {
                parent: NodeId(3),
                after: None,
                item: text(6, "new"),
            },
            Change::Removed {
                id: NodeId(3),
                item: Item::Block(block(
                    3,
                    BlockKind::Paragraph,
                    vec![text(6, "new"), text(4, "hello")],
                )),
            },
            NodeId(6),
        ),
    ] {
        assert_error(vec![first, second], Some(1), DuplicateRecord(id));
    }
}

#[test]
fn rejects_edits_that_break_the_dialogs_container() {
    for (record, reason) in [
        (
            Change::BlockMeta {
                id: NodeId(2),
                kind: BlockKind::Paragraph,
                key: None,
                label: None,
                stable: None,
                rows_below: None,
            },
            InvalidDialogsKind(NodeId(2)),
        ),
        (
            Change::BlockMeta {
                id: NodeId(3),
                kind: BlockKind::Dialogs,
                key: None,
                label: None,
                stable: None,
                rows_below: None,
            },
            InvalidDialogsKind(NodeId(3)),
        ),
        (
            Change::Added {
                parent: NodeId(2),
                after: None,
                item: text(6, "new"),
            },
            InvalidDialogItem(NodeId(6)),
        ),
        (
            Change::Moved {
                id: NodeId(4),
                parent: NodeId(2),
                after: None,
            },
            InvalidDialogItem(NodeId(4)),
        ),
    ] {
        assert_error(vec![record], Some(0), reason);
    }
}

pub(super) fn assert_error(records: Vec<Change>, index: Option<usize>, reason: ApplyErrorReason) {
    let before = model();
    assert_eq!(
        apply(&before, &set(records)),
        Err(ApplyError { index, reason })
    );
    assert_eq!(before, model());
}
