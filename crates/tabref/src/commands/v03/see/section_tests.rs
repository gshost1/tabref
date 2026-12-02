#![allow(clippy::unwrap_used)]

use tabref_core::contract::{Block, BlockKind, Item};

use super::*;

#[test]
fn duplicate_section_labels_render_shared_block_refusal() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let mut look: Look = serde_json::from_value(fixture["look"].clone()).unwrap();
    look.model.body.items = [(101, BlockKind::List), (102, BlockKind::Table)]
        .into_iter()
        .map(|(id, kind)| {
            Item::Block(Block {
                id: NodeId(id),
                kind,
                label: Some("Billing".to_owned()),
                items: Vec::new(),
                key: None,
                stable: None,
                rows_below: None,
            })
        })
        .collect();
    let refusal = named_section(&mut look.model, "Billing")
        .unwrap()
        .unwrap_err();
    let mut refs = RefBook::memory(&look.model.tab, 1, Default::default());
    let error = super::super::action::refused(
        &refusal,
        "tabref see",
        None,
        None,
        &look,
        &look,
        &crate::daemon::caller_state::CallerState::default(),
        &mut refs,
        true,
    );
    let details = error.details.unwrap();
    let reply: serde_json::Value =
        serde_json::from_str(details["format_03"].as_str().unwrap()).unwrap();
    assert_eq!(
        reply["text"],
        concat!(
            "error locate_ambiguous: 2 blocks are labelled \"Billing\": [list Billing], [table Billing]\n",
            "hint: tabref do scroll down <ref of a control inside it>"
        )
    );
    assert_eq!(
        reply["error"]["details"]["candidates"],
        json!([{"kind": "list", "label": "Billing"}, {"kind": "table", "label": "Billing"}])
    );
}
