use std::collections::HashSet;

use super::{ApplyErrorReason, Block, Change, Item, NodeId, PageModel};

pub(super) struct Removals<'a> {
    model: &'a PageModel,
    moved: HashSet<NodeId>,
    roots: Vec<(NodeId, &'a Item)>,
}

impl<'a> Removals<'a> {
    pub(super) fn new(model: &'a PageModel, records: &[Change]) -> Self {
        let moved = records
            .iter()
            .filter_map(|record| match record {
                Change::Moved { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        Self {
            model,
            moved,
            roots: Vec::new(),
        }
    }

    pub(super) fn check(&mut self, id: NodeId) -> Result<(), ApplyErrorReason> {
        let Some(item) =
            find(&self.model.body.items, id).or_else(|| find(&self.model.dialogs.items, id))
        else {
            return Ok(());
        };
        for (earlier, earlier_item) in &self.roots {
            if inside(earlier_item, id, &self.moved) {
                return Err(ApplyErrorReason::NestedRemoval(id));
            }
            if inside(item, *earlier, &self.moved) {
                return Err(ApplyErrorReason::NestedRemoval(*earlier));
            }
        }
        self.roots.push((id, item));
        Ok(())
    }
}

fn find(items: &[Item], id: NodeId) -> Option<&Item> {
    items.iter().find_map(|item| {
        if item.id() == id {
            Some(item)
        } else if let Item::Block(Block { items, .. }) = item {
            find(items, id)
        } else {
            None
        }
    })
}

fn inside(root: &Item, id: NodeId, moved: &HashSet<NodeId>) -> bool {
    match root {
        Item::Block(block) => block.items.iter().any(|child| {
            !moved.contains(&child.id()) && (child.id() == id || inside(child, id, moved))
        }),
        _ => false,
    }
}
