use super::*;

fn control(id: u64, role: &str, name: &str) -> Item {
    let Item::Control(mut control) = cap_tests::button(id, name) else {
        unreachable!()
    };
    control.role = role.into();
    Item::Control(control)
}

fn list_item(id: u64, name: &str) -> Item {
    Item::Block(cap_tests::block(
        id,
        BlockKind::ListItem,
        None,
        vec![control(id + 1_000, "option", name)],
    ))
}

fn popup_list(id: u64, options: usize) -> Item {
    Item::Block(cap_tests::block(
        id,
        BlockKind::List,
        Some("Categories"),
        (1..=options)
            .map(|n| list_item(id + n as u64, &format!("Category {n}")))
            .collect(),
    ))
}

fn render_insertion(
    look: &Look,
    before: &tabref_core::contract::PageModel,
) -> (Vec<String>, RefBook) {
    let mut refs = RefBook::memory(&look.model.tab, 1, HashMap::new());
    let shown = render_view_reply(before, &Default::default(), &[], &mut refs);
    let update = render_delta(
        Delta {
            look,
            since: None,
            before: Some(before),
            cursor: Some(&shown.cursor),
            receipt_target: None,
        },
        &mut refs,
    );
    (update.lines, refs)
}

#[test]
fn an_addition_after_a_printed_combobox_is_not_in_parts_not_shown() {
    let combobox = control(11, "combobox", "Category");
    let popup = popup_list(100, 18);
    let wrapper_before = cap_tests::block(10, BlockKind::Generic, None, vec![combobox.clone()]);
    let wrapper_after =
        cap_tests::block(10, BlockKind::Generic, None, vec![combobox, popup.clone()]);
    let look = cap_tests::look(
        vec![Item::Block(wrapper_after)],
        vec![Change::Added {
            parent: NodeId(10),
            after: Some(NodeId(11)),
            item: popup,
        }],
    );
    let mut before = look.model.clone();
    before.version = 1;
    before.body.items = vec![Item::Block(wrapper_before)];
    let (lines, _) = render_insertion(&look, &before);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("+ list \"Categories\"")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("Category 1")),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.contains("parts not shown")),
        "{lines:?}"
    );
}

#[test]
fn an_addition_below_the_printed_row_window_stays_in_parts_not_shown() {
    let before_rows: Vec<_> = (1..=25)
        .map(|n| list_item(100 + n, &format!("Row {n}")))
        .collect();
    let mut after_rows = before_rows.clone();
    let added = list_item(126, "Added row 26");
    after_rows.push(added.clone());
    let look = cap_tests::look(
        vec![Item::Block(cap_tests::block(
            100,
            BlockKind::List,
            Some("Rows"),
            after_rows,
        ))],
        vec![Change::Added {
            parent: NodeId(100),
            after: Some(NodeId(125)),
            item: added,
        }],
    );
    let mut before = look.model.clone();
    before.version = 1;
    before.body.items = vec![Item::Block(cap_tests::block(
        100,
        BlockKind::List,
        Some("Rows"),
        before_rows,
    ))];
    let (lines, refs) = render_insertion(&look, &before);
    assert!(
        lines.iter().any(|line| line.contains("parts not shown")),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.contains("Added row 26")),
        "{lines:?}"
    );
    assert_eq!(refs.number(&look.model.tab, NodeId(1_126)), None);
}

#[test]
fn an_addition_inside_the_printed_row_window_is_shown() {
    let before_rows: Vec<_> = (1..=25)
        .map(|n| list_item(100 + n, &format!("Row {n}")))
        .collect();
    let mut after_rows = before_rows.clone();
    let added = list_item(126, "Added inside");
    after_rows.insert(19, added.clone());
    let look = cap_tests::look(
        vec![Item::Block(cap_tests::block(
            100,
            BlockKind::List,
            Some("Rows"),
            after_rows,
        ))],
        vec![Change::Added {
            parent: NodeId(100),
            after: Some(NodeId(119)),
            item: added,
        }],
    );
    let mut before = look.model.clone();
    before.version = 1;
    before.body.items = vec![Item::Block(cap_tests::block(
        100,
        BlockKind::List,
        Some("Rows"),
        before_rows,
    ))];
    let (lines, _) = render_insertion(&look, &before);
    assert!(
        lines.iter().any(|line| line.contains("Added inside")),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|line| !line.contains("parts not shown")),
        "{lines:?}"
    );
}
