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
