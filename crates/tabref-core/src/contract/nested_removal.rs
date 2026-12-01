use super::{ApplyErrorReason, Block, Item, NodeId, PageModel};

pub(super) struct Removals<'a> {
    model: &'a PageModel,
    roots: Vec<(NodeId, &'a Item)>,
}

impl<'a> Removals<'a> {
    pub(super) fn new(model: &'a PageModel) -> Self {
        Self {
            model,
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
            if inside(earlier_item, id) {
                return Err(ApplyErrorReason::NestedRemoval(id));
            }
            if inside(item, *earlier) {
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

fn inside(root: &Item, id: NodeId) -> bool {
    match root {
        Item::Block(block) => block
            .items
            .iter()
            .any(|child| child.id() == id || inside(child, id)),
        _ => false,
    }
}
