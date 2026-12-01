use tabref_core::AccessibilityNode;
use tabref_core::contract::Hit;

use super::hits as search_hits;
use crate::engine::legacy::control_id;
use crate::outline::outline_builder::Loaders;
use crate::outline::test_dom::TestDom;
use crate::{ElementToken, OutlineInput, RefLabel, search_text};

fn hits(input: &OutlineInput, ax: &AccessibilityNode, text: &str, role: Option<&str>) -> Vec<Hit> {
    search_hits(
        input,
        (&Loaders::new(), &mut Default::default()),
        ax,
        text,
        role,
    )
}

#[test]
fn search_preserves_each_dom_match_including_hidden_text_and_its_expander() {
    let mut dom = TestDom::new();
    let heading = dom.element(2, "h2", &[], Some("block"));
    dom.text(heading, "Orders", true);
    let paragraph = dom.element(2, "p", &[], Some("block"));
    dom.text(paragraph, "Edit the first order", true);
    let heading = dom.element(2, "h2", &[], Some("block"));
    dom.text(heading, "Inventory", true);
    let button = dom.element(
        2,
        "button",
        &[("aria-controls", "panel")],
        Some("inline-block"),
    );
    dom.text(button, "Edit inventory", true);
    let panel = dom.element(2, "div", &[("id", "panel")], None);
    dom.text(panel, "Edit private notes", false);

    let backend = dom.tree.nodes[button].backend_id;
    let token = ElementToken::parse(&format!("cdp:T1:F1:fixture-loader:{backend}")).unwrap();
    let mut input = OutlineInput {
        trees: vec![dom.tree],
        ..OutlineInput::default()
    };
    input.refs.insert(
        ("T1".into(), backend),
        RefLabel {
            ref_text: token.to_string(),
            role: "button".into(),
            name: Some("Edit inventory".into()),
            clickable: true,
            ..RefLabel::default()
        },
    );
    let (expected, count) = search_text(&input, "Edit", usize::MAX);
    let actual = hits(&input, &AccessibilityNode::default(), "Edit", None);
    assert_eq!(count, 3);
    assert_eq!(actual.len(), expected.len());
    for (actual, expected) in actual.iter().zip(expected) {
        let Hit {
            hits,
            section,
            line,
            control,
            hidden,
            expander,
        } = actual;
        assert_eq!(
            (*hits, section, line, *hidden),
            (
                expected.hits,
                &expected.section,
                &expected.line,
                expected.hidden
            )
        );
        for (actual, expected) in [(control, expected.control), (expander, expected.expander)] {
            match (actual, expected) {
                (Some(actual), Some(expected)) => {
                    assert_eq!(actual.id, control_id(&token));
                    assert_eq!(actual.role, expected.role);
                    assert_eq!(actual.name, expected.name);
                    assert_eq!(actual.href, expected.href);
                    assert_eq!(actual.value, expected.value);
                    assert_eq!(actual.states, expected.states);
                    assert_eq!(actual.options, expected.options);
                    assert!(actual.addressable && actual.clickable);
                }
                (None, None) => {}
                _ => panic!("search did not preserve control or expander"),
            }
        }
    }
    assert_eq!(actual[0].section, ["Orders"]);
    assert_eq!(actual[1].section, ["Inventory"]);
    assert!(actual[2].hidden);
    assert_eq!(actual[2].expander.as_ref().unwrap().id, control_id(&token));

    let mut origin = token.clone();
    origin.loader_id = "current-loader".into();
    let loaders = Loaders::from([(
        (origin.target_id.clone(), origin.frame_id.clone()),
        origin.loader_id.clone(),
    )]);
    let tracked = crate::outline::build::outline_with_origins(&input, Some(&loaders));
    let mut look_tokens = Default::default();
    super::ModelBuilder {
        input: &input,
        tokens: &mut look_tokens,
    }
    .block(
        tracked.outline.body,
        tabref_core::contract::NodeId(1),
        tracked.body,
    );
    let mut search_tokens = Default::default();
    let hits = search_hits(
        &input,
        (&loaders, &mut search_tokens),
        &AccessibilityNode::default(),
        "Edit",
        None,
    );
    let id = control_id(&origin);
    assert_ne!(id, control_id(&token));
    assert_eq!(look_tokens.get(&id), Some(&origin));
    assert_eq!(search_tokens.get(&id), Some(&origin));
    assert_eq!(hits[1].control.as_ref().unwrap().id, id);
    assert_eq!(hits[2].expander.as_ref().unwrap().id, id);
}

#[test]
fn role_filter_matches_ax_sources_before_suppressing_ancestor_hits() {
    let mut root = AccessibilityNode {
        role: "textfield".into(),
        ..AccessibilityNode::default()
    };
    root.identity.value = Some("Edit draft".into());
    root.ref_id = Some("s1:e2".into());
    let mut child = AccessibilityNode {
        role: "statictext".into(),
        ..AccessibilityNode::default()
    };
    child.identity.name = Some("Edit label".into());
    root.children.push(child);
    let input = OutlineInput::default();
    let typed = hits(&input, &root, "edit", Some(" TextBox "));
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0].line, "s1:e2 textfield value=\"Edit draft\"");
    assert!(typed[0].control.is_none());
    let all = hits(&input, &root, "edit", None);
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].line,
        "text \"Edit label\" in s1:e2 textfield value=\"Edit draft\""
    );
    assert!(all[0].control.is_none());
}

#[test]
fn merged_search_keeps_ax_only_matches_in_dom_order_without_repeating_dom_text() {
    let mut dom = TestDom::new();
    let heading = dom.element(2, "h2", &[], Some("block"));
    dom.text(heading, "Orders", true);
    let button = dom.element(2, "button", &[], Some("block"));
    let paragraph = dom.element(2, "p", &[], Some("block"));
    dom.text(paragraph, "Edit the first order", true);
    let backend = dom.tree.nodes[button].backend_id;
    let token = ElementToken::parse(&format!("cdp:T1:F1:fixture-loader:{backend}")).unwrap();
    let mut input = OutlineInput {
        trees: vec![dom.tree],
        ..OutlineInput::default()
    };
    input.refs.insert(
        ("T1".into(), backend),
        RefLabel {
            ref_text: token.to_string(),
            role: "button".into(),
            name: Some("Edit inventory".into()),
            ..RefLabel::default()
        },
    );
    let mut ax_button = AccessibilityNode {
        role: "button".into(),
        ..AccessibilityNode::default()
    };
    ax_button.identity.name = Some("Edit inventory".into());
    ax_button.identity.retained_object = Some(token.to_string());
    let mut ax_text = AccessibilityNode::default();
    ax_text.identity.name = Some("Edit the first order".into());
    let root = AccessibilityNode {
        children: vec![ax_button, ax_text],
        ..AccessibilityNode::default()
    };
    let results = hits(&input, &root, "Edit", None);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].line, "Edit inventory");
    assert_eq!(results[0].section, ["Orders"]);
    assert_eq!(results[0].control.as_ref().unwrap().id, control_id(&token));
    assert_eq!(results[1].line, "Edit the first order");
}
