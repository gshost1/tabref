use serde::{Deserialize, Serialize};
use tabref_core::contract::{Block, Item, NodeId, PageModel};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Cursor {
    pub(crate) version: u64,
    pub(crate) shown: Shown,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub(crate) struct Shown {
    pub(crate) ids: Vec<NodeId>,
    pub(crate) cuts: Vec<CutRegion>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct CutRegion {
    pub(crate) first: NodeId,
    pub(crate) last: NodeId,
    pub(crate) command: String,
}

pub(super) fn document_order(model: &PageModel) -> Vec<NodeId> {
    let mut order = Vec::new();
    for block in [&model.dialogs, &model.body] {
        append_order(block, &mut order);
    }
    order
}

pub(super) fn append_order(block: &Block, order: &mut Vec<NodeId>) {
    order.push(block.id);
    for item in &block.items {
        match item {
            Item::Block(block) => append_order(block, order),
            Item::Break { .. } => {}
            _ => order.push(item.id()),
        }
    }
}
