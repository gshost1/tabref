use super::test_model::*;
use super::*;

#[test]
fn a_surviving_anchor_does_not_tie_a_move_to_the_removal() {
    let before = model();
    let move_anchor = Change::Moved {
        id: NodeId(4),
        parent: before.body.id,
        after: None,
    };
    let remove_ancestor = Change::Removed {
        id: NodeId(3),
        item: Item::Block(block(3, BlockKind::Paragraph, vec![])),
    };
    let move_after_anchor = Change::Moved {
        id: NodeId(5),
        parent: before.body.id,
        after: Some(NodeId(4)),
    };
    let canonical = set(vec![
        move_anchor.clone(),
        remove_ancestor.clone(),
        move_after_anchor.clone(),
    ]);
    let after = apply(&before, &canonical).unwrap();
    assert_eq!(check_order(&before, &after, &canonical), Ok(()));
    assert!(
        check_order(
            &before,
            &after,
            &set(vec![move_anchor, move_after_anchor, remove_ancestor])
        )
        .is_err()
    );
}

#[test]
fn title_then_url_each_at_most_once() {
    use super::ApplyErrorReason::TitleOrUrlNotFirst;
    use super::apply_rejection_tests::assert_error;
    let title = Change::Title {
        old: "old".into(),
        new: "new".into(),
    };
    let url = Change::Url {
        old: "https://example.test/old".into(),
        new: "https://example.test/new".into(),
    };
    let before = model();
    let both = set(vec![title.clone(), url.clone()]);
    let after = apply(&before, &both).unwrap();
    assert_eq!(check_order(&before, &after, &both), Ok(()));
    assert_error(
        vec![url.clone(), title.clone()],
        Some(1),
        TitleOrUrlNotFirst,
    );
    assert_error(vec![title.clone(), title], Some(1), TitleOrUrlNotFirst);
    assert_error(vec![url.clone(), url], Some(1), TitleOrUrlNotFirst);
}

#[test]
fn a_removed_block_takes_its_subtree_in_either_order() {
    use super::ApplyErrorReason::NestedRemoval;
    use super::apply_rejection_tests::assert_error;
    let before = model();
    let child = Change::Removed {
        id: NodeId(4),
        item: text(4, "hello"),
    };
    let parent = Change::Removed {
        id: NodeId(3),
        item: Item::Block(block(3, BlockKind::Paragraph, vec![text(4, "hello")])),
    };
    assert_error(
        vec![child.clone(), parent.clone()],
        Some(1),
        NestedRemoval(NodeId(4)),
    );
    assert_error(
        vec![parent.clone(), child.clone()],
        Some(1),
        NestedRemoval(NodeId(4)),
    );
    let after = apply(&before, &set(vec![parent.clone()])).unwrap();
    for records in [vec![child.clone(), parent.clone()], vec![parent, child]] {
        assert_eq!(
            check_order(&before, &after, &set(records)),
            Err(ApplyError {
                index: Some(1),
                reason: NestedRemoval(NodeId(4)),
            })
        );
    }
}

#[test]
fn a_child_moved_out_first_leaves_its_old_parent_removable() {
    let before = model();
    let records = set(vec![
        Change::Moved {
            id: NodeId(4),
            parent: before.body.id,
            after: None,
        },
        Change::Removed {
            id: NodeId(3),
            item: Item::Block(block(3, BlockKind::Paragraph, vec![])),
        },
    ]);
    let after = apply(&before, &records).unwrap();
    assert_eq!(check_order(&before, &after, &records), Ok(()));
}

#[test]
fn a_child_removed_from_a_moved_out_subtree_is_not_nested() {
    let mut before = model();
    let inner = Item::Block(block(
        11,
        BlockKind::Generic,
        vec![text(12, "a"), text(14, "b")],
    ));
    before.body.items = vec![Item::Block(block(
        10,
        BlockKind::Generic,
        vec![inner, text(13, "c")],
    ))];
    let changes = set(vec![
        Change::Moved {
            id: NodeId(11),
            parent: before.body.id,
            after: None,
        },
        Change::Removed {
            id: NodeId(14),
            item: text(14, "b"),
        },
        Change::Removed {
            id: NodeId(10),
            item: Item::Block(block(10, BlockKind::Generic, vec![text(13, "c")])),
        },
    ]);
    let after = apply(&before, &changes).unwrap();
    assert_eq!(check_order(&before, &after, &changes), Ok(()));
}
