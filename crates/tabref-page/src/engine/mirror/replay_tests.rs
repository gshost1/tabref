use serde_json::json;
use tabref_core::AppError;

use super::*;

fn frame(nodes_left: usize) -> Result<FrameDom, serde_json::Error> {
    serde_json::from_value(json!({
        "doc":"d", "url":"about:blank", "seq":4, "roots":[1],
        "nodes":[{"id":1,"k":"el","kids":[2]},{"id":2,"k":"text","text":"old"}],
        "nodes_left": nodes_left
    }))
    .map(FrameDom::new)
}

#[test]
fn ingest_masks_password_dump_and_records() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = FrameDom::new(serde_json::from_value(json!({
        "doc":"d", "url":"about:blank", "seq":1, "roots":[1], "nodes_left":0,
        "nodes":[{"id":1,"k":"el","tag":"input","attrs":{"type":"PASSWORD","value":"clear"},"value":"clear"}]
    }))?);
    let mask = crate::mirror::password::HIDDEN_VALUE;
    assert_eq!(dom.nodes[&1].properties.value.as_deref(), Some(mask));
    assert_eq!(dom.nodes[&1].attrs["value"], mask);
    dom.replay(serde_json::from_value(json!({
        "doc":"d", "url":"about:blank", "seq":2, "v":1,
        "records":[
            {"t":"attr","id":1,"name":"value","value":"clear again"},
            {"t":"prop","id":1,"value":""},
            {"t":"children","target":0,"prev":1,"removed":[],"added":[{"root":2,"nodes":[
                {"id":2,"k":"el","tag":"input","attrs":{"role":"password"},"value":"clear"}
            ]}]}
        ]
    }))?)?;
    assert_eq!(dom.nodes[&1].attrs["value"], mask);
    assert_eq!(dom.nodes[&1].properties.value.as_deref(), Some(""));
    assert_eq!(dom.nodes[&2].properties.value.as_deref(), Some(mask));
    Ok(())
}

#[test]
fn retained_records_apply_alongside_budget_gaps() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = frame(10)?;
    let impact = dom
        .replay(serde_json::from_value(json!({
            "doc":"d","seq":5,"v":1,"url":"about:blank",
            "records":[
                {"t":"text","id":7,"text":"over budget"},
                {"t":"text","id":2,"text":"new"},
                {"t":"children","target":1,"prev":9,"removed":[2],"added":[
                    {"root":3,"nodes":[{"id":3,"k":"text","text":"also over budget"}]}
                ]}
            ]
        }))?)?
        .ok_or_else(|| AppError::internal("batch was skipped"))?;
    assert_eq!(dom.seq, 5);
    assert_eq!(impact.uncovered, 2);
    assert!(impact.touched.contains(&2));
    assert!(impact.removed.contains(&2));
    assert!(!dom.nodes.contains_key(&3));
    assert!(dom.nodes[&1].kids.is_empty());
    Ok(())
}

#[test]
fn moves_and_late_shadow_records_replay_in_order() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = frame(0)?;
    let impact = dom
        .replay(serde_json::from_value(json!({
            "doc":"d","seq":5,"v":1,"url":"about:blank",
            "records":[
                {"t":"children","target":1,"prev":null,"removed":[2],"added":[]},
                {"t":"children","target":1,"prev":null,"removed":[],"added":[
                    {"root":3,"nodes":[{"id":3,"k":"shadow","kids":[2]},
                        {"id":2,"k":"text","text":"new"}]}
                ]}
            ]
        }))?)?
        .ok_or_else(|| AppError::internal("batch was skipped"))?;
    assert_eq!(impact.uncovered, 0);
    assert_eq!(dom.nodes[&1].shadow, Some(3));
    assert_eq!(dom.parents[&2], 3);
    assert_eq!(dom.nodes[&2].text.as_deref(), Some("new"));
    Ok(())
}
