use std::collections::HashMap;

use serde_json::json;
use tabref_core::contract::Item;

use super::super::ax::{AxCache, AxControl};
use super::*;
use crate::mirror::{Facts, NodeId as DomId, Rect};

fn fixture_dom() -> FrameDom {
    serde_json::from_value(json!({
        "doc":"d", "url":"https://example.test/", "seq":1, "roots":[1], "nodes_left":0,
        "nodes":[
            {"id":1,"k":"el","tag":"body","kids":[2]},
            {"id":2,"k":"el","tag":"div","attrs":{"style":"position:relative"},"kids":[3,18]},
            {"id":3,"k":"el","tag":"label","attrs":{"for":"cat"},"kids":[4,5,7,10,12,14,16],"forwardingLabel":true},
            {"id":4,"k":"text","text":"Category"},
            {"id":5,"k":"el","tag":"textarea","kids":[6]},
            {"id":6,"k":"text","text":"Default textarea value"},
            {"id":7,"k":"el","tag":"select","kids":[8]},
            {"id":8,"k":"el","tag":"option","kids":[9]},
            {"id":9,"k":"text","text":"Option text"},
            {"id":10,"k":"el","tag":"script","kids":[11]},
            {"id":11,"k":"text","text":"/* script text */"},
            {"id":12,"k":"el","tag":"style","kids":[13]},
            {"id":13,"k":"text","text":"/* style text */"},
            {"id":14,"k":"el","tag":"span","attrs":{"hidden":""},"kids":[15]},
            {"id":15,"k":"text","text":"Hidden span"},
            {"id":16,"k":"el","tag":"span","attrs":{"style":"display:none"},"kids":[17]},
            {"id":17,"k":"text","text":"CSS-hidden span"},
            {"id":18,"k":"el","tag":"input","attrs":{"id":"cat","role":"combobox","aria-expanded":"false"},"kids":[]}
        ]
    }))
    .map(FrameDom::new)
    .unwrap()
}

fn fact(id: DomId, display: &str) -> (DomId, Facts) {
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
            hidden: false,
        },
    )
}

fn control(role: &str, name: Option<&str>) -> AxControl {
    AxControl {
        role: role.into(),
        name: name.map(str::to_owned),
        value: None,
        states: vec![],
        clickable: true,
    }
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

fn project_fixture() -> Vec<(String, String)> {
    let dom = fixture_dom();
    let facts: HashMap<_, _> = [
        fact(1, "block"),
        fact(2, "block"),
        fact(3, "inline"),
        fact(5, "inline-block"),
        fact(7, "inline-block"),
        fact(8, "block"),
        fact(10, "none"),
        fact(12, "none"),
        fact(14, "none"),
        fact(16, "none"),
        fact(18, "inline-block"),
    ]
    .into_iter()
    .collect();
    let mut ax = AxCache::default();
    ax.controls.insert(3, control("group", None));
    ax.controls.insert(5, control("textfield", None));
    ax.controls.insert(7, control("combobox", None));
    ax.controls
        .insert(18, control("combobox", Some("Category")));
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

#[test]
fn container_group_label_keeps_its_fallback_name() {
    let shapes = project_fixture();
    assert_eq!(
        shapes
            .iter()
            .find(|(role, _)| role == "group")
            .map(|(_, name)| name.as_str()),
        Some("Category")
    );
    assert_eq!(
        shapes.iter().filter(|(role, _)| role == "combobox").count(),
        2
    );
    assert!(shapes.iter().any(|(role, _)| role == "textfield"));
}
