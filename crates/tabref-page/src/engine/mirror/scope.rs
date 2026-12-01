use std::collections::HashSet;

use tabref_core::{
    AppError,
    contract::{Block, Item, NodeId, PageModel},
};

pub(super) fn scope(model: &mut PageModel, id: NodeId) -> Result<(), AppError> {
    if model.body.id == id {
        return Ok(());
    }
    if model.dialogs.id == id {
        model.body.items.clear();
    } else {
        let item = find(&model.body, id)
            .or_else(|| find(&model.dialogs, id))
            .ok_or_else(|| AppError::stale_ref(&id.0.to_string()))?;
        if let Item::Block(block) = item {
            model.body = block.clone();
        } else {
            model.body.items = vec![item.clone()];
        }
        model.dialogs.items.clear();
    }
    let mut included = HashSet::new();
    collect(&model.body, &mut included);
    collect(&model.dialogs, &mut included);
    model.ref_order.retain(|node| included.contains(&node.id));
    Ok(())
}

fn find(block: &Block, id: NodeId) -> Option<&Item> {
    block.items.iter().find_map(|item| {
        if item.id() == id {
            Some(item)
        } else if let Item::Block(block) = item {
            find(block, id)
        } else {
            None
        }
    })
}

fn collect(block: &Block, included: &mut HashSet<NodeId>) {
    included.insert(block.id);
    for item in &block.items {
        included.insert(item.id());
        if let Item::Block(block) = item {
            collect(block, included);
        }
    }
}
