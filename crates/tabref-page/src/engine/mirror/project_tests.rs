use std::collections::HashMap;

use serde_json::json;
use tabref_core::contract::Item;

use super::super::ax::{AxCache, AxControl};
use super::*;
use crate::mirror::{Batch, Facts, NodeId as DomId, Rect};

fn dom(attrs: serde_json::Value) -> FrameDom {
    serde_json::from_value(json!({
        "doc":"d", "url":"https://example.test/", "seq":1, "roots":[1], "nodes_left":0,
        "nodes":[
            {"id":1,"k":"el","tag":"body","kids":[2]},
            {"id":2,"k":"el","tag":"ul","attrs":attrs,"kids":[3,5]},
            {"id":3,"k":"el","tag":"li","attrs":{"role":"option"},"kids":[4]},
            {"id":4,"k":"text","text":"Announcements"},
            {"id":5,"k":"el","tag":"li","attrs":{"role":"option"},"kids":[6]},
            {"id":6,"k":"text","text":"Engineering"}
        ]
    }))
    .map(FrameDom::new)
    .unwrap()
}

fn facts(list_display: &str, hidden: bool) -> HashMap<DomId, Facts> {
    [
        (1, "block"),
        (2, list_display),
        (3, "list-item"),
        (5, "list-item"),
    ]
    .into_iter()
    .map(|(id, display)| {
        (
            id,
            Facts {
                id,
                display: display.into(),
                visibility: "visible".into(),
                content_visibility: "visible".into(),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 10.0,
                    height: 10.0,
                },
                inert: false,
                hidden: hidden && id == 2,
            },
        )
    })
    .collect()
}

fn ax_control(role: &str, name: &str) -> AxControl {
    AxControl {
        role: role.into(),
        name: Some(name.into()),
        value: None,
        states: vec![],
        clickable: true,
    }
}

fn revealed_ax() -> AxCache {
    let mut ax = AxCache::default();
    ax.controls.insert(2, ax_control("listbox", "Categories"));
    ax.controls.insert(3, ax_control("option", "Announcements"));
    ax.controls.insert(5, ax_control("option", "Engineering"));
    ax
}

fn control_shapes(items: &[Item]) -> Vec<(String, String)> {
    let mut result = Vec::new();
    for item in items {
        match item {
            Item::Control(control) => result.push((control.role.clone(), control.name.clone())),
            Item::Block(block) => result.extend(control_shapes(&block.items)),
            _ => {}
        }
    }
    result
}

fn unhidden_listbox_reprojects_its_options(
    attrs: serde_json::Value,
    mutation: serde_json::Value,
    hidden: bool,
) {
    let mut dom = dom(attrs);
    let tab = "tab".to_owned();
    let frame = tab.clone();
    let mut ids = MirrorModelStore::default();
    ids.set_document(&tab, "d");
    let mut projection = Projection::default();
    let initial_facts = facts("none", hidden);
    let initial_ax = AxCache::default();
    let initial = projection
        .project(
            &Input {
                tab: &tab,
                frame: &frame,
                dom: &dom,
                facts: &initial_facts,
                ax: &initial_ax,
            },
            &mut ids,
        )
        .unwrap();
    assert!(initial.items.is_empty(), "{:?}", initial.items);

    let batch: Batch = serde_json::from_value(json!({
        "doc":"d", "url":"https://example.test/", "seq":2, "v":1,
        "records":[mutation]
    }))
    .unwrap();
    let impact = dom.replay(batch).unwrap().unwrap();
    assert!(impact.subtree.contains(&2), "{impact:?}");

    let revealed_facts = facts("block", false);
    let revealed_ax = revealed_ax();
    let input = Input {
        tab: &tab,
        frame: &frame,
        dom: &dom,
        facts: &revealed_facts,
        ax: &revealed_ax,
    };
    projection.invalidate(&input, &impact, &[2, 3, 5], &mut ids);
    let after = projection.project(&input, &mut ids).unwrap();
    assert_eq!(
        control_shapes(&after.items),
        [
            ("listbox".to_owned(), String::new()),
            ("option".to_owned(), "Announcements".to_owned()),
            ("option".to_owned(), "Engineering".to_owned()),
        ]
    );
}

#[test]
fn removing_hidden_reprojects_listbox_options() {
    unhidden_listbox_reprojects_its_options(
        json!({"role":"listbox","aria-label":"Categories","hidden":""}),
        json!({"t":"attr","id":2,"name":"hidden","value":null}),
        true,
    );
}

#[test]
fn removing_a_display_none_class_reprojects_listbox_options() {
    unhidden_listbox_reprojects_its_options(
        json!({"role":"listbox","aria-label":"Categories","class":"closed"}),
        json!({"t":"attr","id":2,"name":"class","value":null}),
        false,
    );
}

fn project_shapes(
    nodes: serde_json::Value,
    fact_specs: &[(u64, &str, &str, &str)],
    ax_specs: &[(u64, &str, &str)],
) -> Vec<(String, String)> {
    let dom: FrameDom = serde_json::from_value(json!({
        "doc":"d", "url":"https://example.test/", "seq":1, "roots":[1], "nodes_left":0,
        "nodes":nodes
    }))
    .map(FrameDom::new)
    .unwrap();
    let facts: HashMap<DomId, Facts> = fact_specs
        .iter()
        .map(|&(id, display, visibility, content_visibility)| {
            (
                id,
                Facts {
                    id,
                    display: display.into(),
                    visibility: visibility.into(),
                    content_visibility: content_visibility.into(),
                    rect: Rect {
                        x: 0.0,
                        y: 0.0,
                        width: 10.0,
                        height: 10.0,
                    },
                    inert: false,
                    hidden: false,
                },
            )
        })
        .collect();
    let mut ax = AxCache::default();
    for &(id, role, name) in ax_specs {
        ax.controls.insert(id, ax_control(role, name));
    }
    let tab = "tab".to_owned();
    let frame = tab.clone();
    let mut ids = MirrorModelStore::default();
    ids.set_document(&tab, "d");
    let items = Projection::default()
        .project(
            &Input {
                tab: &tab,
                frame: &frame,
                dom: &dom,
                facts: &facts,
                ax: &ax,
            },
            &mut ids,
        )
        .unwrap()
        .items;
    control_shapes(&items)
}

fn hidden_link_nodes(with_list: bool) -> serde_json::Value {
    if with_list {
        json!([
            {"id":1,"k":"el","tag":"body","kids":[2]},
            {"id":2,"k":"el","tag":"a","attrs":{"href":"/x"},"kids":[3]},
            {"id":3,"k":"el","tag":"div","kids":[4]},
            {"id":4,"k":"el","tag":"ul","kids":[5]},
            {"id":5,"k":"el","tag":"li","kids":[6]},
            {"id":6,"k":"text","text":"Hidden item"}
        ])
    } else {
        json!([
            {"id":1,"k":"el","tag":"body","kids":[2]},
            {"id":2,"k":"el","tag":"a","attrs":{"href":"/x"},"kids":[3]},
            {"id":3,"k":"el","tag":"div","kids":[4]},
            {"id":4,"k":"text","text":"hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden hidden"}
        ])
    }
}

fn hidden_link_facts(
    content_visibility: &'static str,
) -> Vec<(u64, &'static str, &'static str, &'static str)> {
    vec![
        (1, "block", "visible", "visible"),
        (2, "inline", "visible", "visible"),
        (3, "none", "visible", content_visibility),
        (4, "block", "visible", "visible"),
        (5, "list-item", "visible", "visible"),
    ]
}

#[test]
fn structure_under_display_none_does_not_open_a_container() {
    assert_eq!(
        project_shapes(
            hidden_link_nodes(true),
            &hidden_link_facts("visible"),
            &[(2, "link", "Open")]
        ),
        [("link".to_owned(), "Open".to_owned())]
    );
}

#[test]
fn text_under_display_none_does_not_open_a_container() {
    assert_eq!(
        project_shapes(
            hidden_link_nodes(false),
            &hidden_link_facts("visible"),
            &[(2, "link", "Open")]
        ),
        [("link".to_owned(), "Open".to_owned())]
    );
}

#[test]
fn content_visibility_hidden_does_not_open_a_container() {
    assert_eq!(
        project_shapes(
            hidden_link_nodes(true),
            &hidden_link_facts("hidden"),
            &[(2, "link", "Open")]
        ),
        [("link".to_owned(), "Open".to_owned())]
    );
}

#[test]
fn content_visibility_hidden_keeps_the_elements_own_box() {
    let facts = [
        (1, "block", "visible", "visible"),
        (2, "inline", "visible", "visible"),
        (3, "block", "visible", "visible"),
        (4, "block", "visible", "hidden"),
        (5, "list-item", "visible", "visible"),
    ];
    assert_eq!(
        project_shapes(hidden_link_nodes(true), &facts, &[(2, "link", "Open")]),
        [("link".to_owned(), String::new())]
    );
}

#[test]
fn missing_layout_does_not_open_a_container() {
    let facts: Vec<_> = hidden_link_facts("visible")
        .into_iter()
        .filter(|(id, ..)| *id != 3)
        .collect();
    assert_eq!(
        project_shapes(hidden_link_nodes(true), &facts, &[(2, "link", "Open")]),
        [("link".to_owned(), "Open".to_owned())]
    );
}

#[test]
fn visibility_hidden_is_not_an_absolute_subtree_block() {
    let facts = [
        (1, "block", "visible", "visible"),
        (2, "inline", "visible", "visible"),
        (3, "block", "hidden", "visible"),
        (4, "block", "visible", "visible"),
        (5, "list-item", "visible", "visible"),
    ];
    assert_eq!(
        project_shapes(hidden_link_nodes(true), &facts, &[(2, "link", "Open")]),
        [("link".to_owned(), String::new())]
    );
}

fn summary_shapes(role: &str) -> Vec<(String, String)> {
    let nodes = json!([
        {"id":1,"k":"el","tag":"body","kids":[2]},
        {"id":2,"k":"el","tag":"details","kids":[3]},
        {"id":3,"k":"el","tag":"summary","kids":[4,6]},
        {"id":4,"k":"el","tag":"div","attrs":{"role":role},"kids":[5]},
        {"id":5,"k":"text","text":"Title"},
        {"id":6,"k":"el","tag":"span","kids":[7]},
        {"id":7,"k":"text","text":"Extra"}
    ]);
    let facts = [
        (1, "block", "visible", "visible"),
        (2, "block", "visible", "visible"),
        (3, "list-item", "visible", "visible"),
        (4, "block", "visible", "visible"),
        (6, "inline", "visible", "visible"),
    ];
    project_shapes(nodes, &facts, &[(3, "button", "Details")])
}

#[test]
fn summary_semantic_heading_with_a_sibling_is_a_container() {
    let shapes = summary_shapes("HeAdInG presentation");
    assert_eq!(shapes.first().map(|(_, name)| name.as_str()), Some(""));
}

#[test]
fn summary_heading_role_uses_only_the_first_role_token() {
    let shapes = summary_shapes("presentation heading");
    assert_eq!(
        shapes.first(),
        Some(&("button".to_owned(), "Details".to_owned()))
    );
}
