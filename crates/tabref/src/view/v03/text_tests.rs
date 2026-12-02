use super::{NodeId, PageModel, RefBook, ViewOptions, render_main, section_root};
use std::collections::HashMap;
use tabref_core::contract::{BlockKind, Control, Item, StableKey};

const MAIN: &str = include_str!("../../../tests/golden/0.3/main-choice.json");
const ROOT: &str = include_str!("../../../tests/golden/0.3/root-control.json");

fn model(fixture: &str) -> PageModel {
    let mut fixture: serde_json::Value = serde_json::from_str(fixture).unwrap();
    serde_json::from_value(fixture["model"].take()).unwrap()
}

#[test]
fn see_text_main_and_ref_replay_the_existing_views() {
    let main = model(MAIN);
    let mut refs = RefBook::memory(&main.tab, 1, HashMap::new());
    let options = ViewOptions::default();
    assert_eq!(
        render_main(&main, None, &options, &mut refs).text,
        include_str!("../../../tests/golden/0.3/main-choice.txt")
    );

    let root = model(ROOT);
    let mapped = NodeId(root.body.items[1].id().0);
    let mut refs = RefBook::memory(
        &root.tab,
        4,
        HashMap::from([(root.tab.clone(), HashMap::from([(mapped, 3)]))]),
    );
    let id = refs.resolve(&root.tab, "e3").unwrap();
    assert_eq!(
        render_main(&root, Some(id), &options, &mut refs).text,
        include_str!("../../../tests/golden/0.3/root-control.txt")
    );
}

#[test]
fn see_text_section_uses_an_exact_unique_label() {
    let mut replay: serde_json::Value = serde_json::from_str(MAIN).unwrap();
    let body = &mut replay["model"]["body"]["items"];
    body[1]["block"]["label"] = serde_json::json!("Council");
    let model: PageModel = serde_json::from_value(replay["model"].clone()).unwrap();
    let mut refs = RefBook::memory(&model.tab, 1, HashMap::new());
    let root = section_root(&model, "Council").unwrap();
    let text = render_main(&model, Some(root), &ViewOptions::default(), &mut refs).text;
    assert!(text.contains("A longer report about the council decision."));
    assert!(!text.contains("An ad."));
    assert_eq!(
        section_root(&model, "council").unwrap_err().kind(),
        Some("locate_not_found")
    );

    replay["model"]["body"]["items"][0]["block"]["label"] = serde_json::json!("Council");
    let model: PageModel = serde_json::from_value(replay["model"].take()).unwrap();
    assert_eq!(
        section_root(&model, "Council").unwrap_err().kind(),
        Some("locate_ambiguous")
    );
}

fn text(id: u64, text: impl Into<String>) -> Item {
    Item::Text {
        id: NodeId(id),
        text: text.into(),
    }
}

fn button(id: u64, name: &str) -> Item {
    control(id, "button", name)
}

fn control(id: u64, role: &str, name: &str) -> Item {
    Item::Control(Control {
        id: NodeId(id),
        stable: StableKey {
            key: id.to_string(),
            ambiguous: false,
        },
        role: role.into(),
        name: name.into(),
        href: None,
        value: None,
        states: vec![],
        options: vec![],
        clickable: true,
        addressable: true,
    })
}

#[test]
fn drops_equal_neighbor_text_only_inside_its_own_flow() {
    let mut page = model(MAIN);
    let mut nested = page.body.clone();
    nested.id = NodeId(107);
    nested.kind = BlockKind::Generic;
    nested.label = None;
    nested.items = vec![button(108, "Across blocks")];
    page.body.items = vec![
        text(101, "Save"),
        button(102, "Save"),
        text(103, "Save"),
        text(104, "save"),
        Item::Break { id: NodeId(105) },
        text(106, "Across blocks"),
        Item::Block(nested),
    ];
    let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
    let rendered = render_main(&page, None, &ViewOptions::default(), &mut refs);
    let lines = rendered.text.lines().collect::<Vec<_>>();
    assert_eq!(
        lines[1..4],
        [
            "[e1 button Save] save",
            "Across blocks",
            "[e2 button Across blocks]"
        ]
    );
    assert!(rendered.printed.contains(&NodeId(101)));
    assert!(rendered.printed.contains(&NodeId(103)));
}

#[test]
fn keeps_text_when_its_matching_control_name_is_truncated() {
    let mut page = model(MAIN);
    let fits = "é".repeat(80);
    let too_long = "ø".repeat(81);
    page.body.items = vec![
        text(101, &fits),
        button(102, &fits),
        text(103, &too_long),
        button(104, &too_long),
    ];
    let options = ViewOptions {
        full: true,
        ..ViewOptions::default()
    };
    let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
    let rendered = render_main(&page, None, &options, &mut refs);
    assert_eq!(rendered.text.matches(&fits).count(), 1);
    assert!(rendered.text.contains(&too_long));
    assert!(
        rendered
            .text
            .contains(&format!("[e2 button {}…]", "ø".repeat(79)))
    );
}

#[test]
fn labelled_block_inlines_a_single_unlabelled_nested_line() {
    let mut page = model(MAIN);
    let mut nested = page.body.clone();
    nested.id = NodeId(101);
    nested.kind = BlockKind::Generic;
    nested.label = None;
    nested.items = vec![text(102, "Next")];
    let mut nav = nested.clone();
    nav.id = NodeId(103);
    nav.kind = BlockKind::Landmark("navigation".into());
    nav.label = Some("Pages".into());
    nav.items = vec![Item::Block(nested)];
    page.body.items = vec![Item::Block(nav)];
    let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
    let rendered = render_main(&page, None, &ViewOptions::default(), &mut refs);
    assert_eq!(rendered.text.lines().nth(1), Some("Pages: Next"));
}

#[test]
fn flow_packs_110_characters_but_splits_111() {
    let mut page = model(MAIN);
    let first = "a".repeat(24);
    let second = "b".repeat(24);
    for (width, third) in [(110, "c".repeat(24)), (111, "c".repeat(25))] {
        page.body.items = vec![
            control(101, "select", &first),
            button(102, &second),
            button(103, &third),
        ];
        let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
        let rendered = render_main(&page, None, &ViewOptions::default(), &mut refs);
        let left = format!("[e1 select {first}] [e2 button {second}]");
        let right = format!("[e3 button {third}]");
        let packed = format!("{left} {right}");
        assert_eq!(packed.chars().count(), width);
        let expected = if width == 110 {
            vec![packed]
        } else {
            vec![left, right]
        };
        assert_eq!(
            rendered
                .text
                .lines()
                .skip(1)
                .take(expected.len())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn controls_pack_at_40_printed_characters_but_stand_alone_at_41() {
    let mut page = model(MAIN);
    for role in ["button", "select"] {
        for (width, name, printed) in [
            (40, "é".repeat(28), "é".repeat(28)),
            (
                41,
                format!("{}[", "é".repeat(27)),
                format!("{}\\[", "é".repeat(27)),
            ),
        ] {
            page.body.items = vec![button(101, "Before")];
            if role != "button" {
                page.body.items.push(text(102, "Label"));
            }
            page.body
                .items
                .extend([control(103, role, &name), button(104, "After")]);
            let token = format!("[e2 {role} {printed}]");
            assert_eq!(token.chars().count(), width);
            let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
            let rendered = render_main(&page, None, &ViewOptions::default(), &mut refs);
            let expected = match (width, role) {
                (40, "select") => vec![format!(
                    "[e1 button Before] · Label · {token} [e3 button After]"
                )],
                (40, _) => vec![format!("[e1 button Before] {token} [e3 button After]")],
                (_, "select") => vec![
                    "[e1 button Before] Label".into(),
                    token,
                    "[e3 button After]".into(),
                ],
                _ => vec![
                    "[e1 button Before]".into(),
                    token,
                    "[e3 button After]".into(),
                ],
            };
            assert_eq!(
                rendered
                    .text
                    .lines()
                    .skip(1)
                    .take_while(|line| !line.starts_with("-- "))
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn long_link_tokens_do_not_break_paragraph_or_list_prose() {
    let mut page = model(MAIN);
    let title = "Read the complete terms and conditions of the offer";
    for kind in [BlockKind::Paragraph, BlockKind::ListItem] {
        let mut block = page.body.clone();
        block.id = NodeId(101);
        block.kind = kind;
        block.items = vec![
            text(102, "Please"),
            control(103, "link", title),
            text(104, "before ordering."),
        ];
        page.body.items = vec![Item::Block(block)];
        let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
        let rendered = render_main(&page, None, &ViewOptions::default(), &mut refs);
        assert!(
            rendered
                .text
                .lines()
                .any(|line| line.contains(&format!("Please [e1 link {title}] before ordering."))),
            "{}",
            rendered.text
        );
    }
}

#[test]
fn packs_short_flow_items_using_indentation_escapes_and_printed_width() {
    let mut page = model(MAIN);
    let mut block = page.body.clone();
    block.id = NodeId(101);
    block.kind = BlockKind::Generic;
    block.label = Some("Group".into());
    let escaped = "[".repeat(40);
    let long = "x".repeat(41);
    block.items = vec![
        text(102, "Type"),
        control(103, "radio", "Public"),
        button(104, "Internal"),
        Item::Break { id: NodeId(105) },
        text(106, &escaped),
        control(107, "select", "012345678901234"),
        text(108, &long),
        text(109, "Last"),
        text(110, "Two"),
        button(111, "OK"),
    ];
    page.body.items = vec![Item::Block(block)];
    let mut refs = RefBook::memory(&page.tab, 1, HashMap::new());
    let rendered = render_main(&page, None, &ViewOptions::default(), &mut refs);
    let lines = rendered.text.lines().collect::<Vec<_>>();
    assert_eq!(lines[1], "Group:");
    assert_eq!(lines[2], "  Type · [e1 radio Public] [e2 button Internal]");
    assert_eq!(lines[3], format!("  {}", "\\[".repeat(40)));
    assert_eq!(lines[4], "  [e3 select 012345678901234]");
    assert_eq!(lines[5], format!("  {long} Last Two [e4 button OK]"));
}
