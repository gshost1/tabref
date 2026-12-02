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
