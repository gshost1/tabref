use super::*;

#[test]
fn an_added_child_of_a_transparent_wrapper_is_not_in_parts_not_shown() {
    let existing = cap_tests::button(11, "Before");
    let added = cap_tests::button(12, "Categories");
    let wrapper = cap_tests::block(10, BlockKind::Generic, None, vec![existing.clone()]);
    let look = cap_tests::look(
        vec![Item::Block(cap_tests::block(
            10,
            BlockKind::Generic,
            None,
            vec![existing, added.clone()],
        ))],
        vec![Change::Added {
            parent: NodeId(10),
            after: Some(NodeId(11)),
            item: added,
        }],
    );
    let mut before = look.model.clone();
    before.version = 1;
    before.body.items = vec![Item::Block(wrapper)];
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let shown = render_view_reply(&before, &Default::default(), &[], &mut refs);
    assert!(
        shown
            .cursor
            .shown
            .cuts
            .iter()
            .any(|cut| cut.first == NodeId(10))
    );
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
        update.lines.iter().any(|line| line.contains("Categories")),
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
