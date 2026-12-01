use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

use super::changes::{HeaderStage, check_record_placement};
use super::nested_removal::Removals;
use super::{ApplyError, ApplyErrorReason, Block, Change, ChangeSet, Item, NodeId, PageModel};

/// Checks dependency-first document order without replaying the changes.
pub fn check_order(from: &PageModel, to: &PageModel, set: &ChangeSet) -> Result<(), ApplyError> {
    let mut removals = Removals::new(from, &set.records);
    let from = DocumentOrder::new(from);
    let to = DocumentOrder::new(to);
    let mut stage = HeaderStage::default();
    let mut records = Vec::new();
    let mut added_by = HashMap::new();
    for (index, change) in set.records.iter().enumerate() {
        check_record_placement(change, index, set.records.len(), &mut stage)?;
        let (id, kind) = match change {
            Change::Added { item, .. } => {
                register_added(item, item.id(), &mut added_by);
                (item.id(), 0)
            }
            Change::Removed { id, .. } => {
                removals.check(*id).map_err(|reason| ApplyError {
                    index: Some(index),
                    reason,
                })?;
                (*id, 1)
            }
            Change::Moved { id, .. } => (*id, 2),
            Change::Text { id, .. } => (*id, 3),
            Change::Value { id, .. } => (*id, 4),
            Change::States { id, .. } => (*id, 5),
            Change::Replaced { id, .. } => (*id, 6),
            Change::BlockMeta { id, .. } => (*id, 7),
            Change::Meta { .. } | Change::Title { .. } | Change::Url { .. } => continue,
        };
        let order = if matches!(change, Change::Removed { .. }) {
            &from
        } else {
            &to
        };
        let position = order.nodes.get(&id).ok_or(ApplyError {
            index: Some(index),
            reason: ApplyErrorReason::MissingItem(id),
        })?;
        records.push(Record {
            index,
            id,
            key: (position.start, kind),
            change,
        });
    }

    let mut successors = vec![Vec::new(); records.len()];
    let mut pending = vec![0; records.len()];
    for (a, first) in records.iter().enumerate() {
        for (b, second) in records.iter().enumerate() {
            if a != b && precedes(first, second, &from, &to, &added_by) {
                successors[a].push(b);
                pending[b] += 1;
            }
        }
    }

    let mut ready = BinaryHeap::new();
    for (i, record) in records.iter().enumerate() {
        if pending[i] == 0 {
            ready.push(Reverse((record.key, i)));
        }
    }
    for (i, record) in records.iter().enumerate() {
        if ready.pop() != Some(Reverse((record.key, i))) {
            return Err(ApplyError {
                index: Some(record.index),
                reason: ApplyErrorReason::OutOfOrder(record.id),
            });
        }
        for &next in &successors[i] {
            pending[next] -= 1;
            if pending[next] == 0 {
                ready.push(Reverse((records[next].key, next)));
            }
        }
    }
    Ok(())
}

struct Record<'a> {
    index: usize,
    id: NodeId,
    key: (usize, u8),
    change: &'a Change,
}

fn register_added(item: &Item, root: NodeId, added_by: &mut HashMap<NodeId, NodeId>) {
    added_by.insert(item.id(), root);
    if let Item::Block(block) = item {
        for child in &block.items {
            register_added(child, root, added_by);
        }
    }
}

fn precedes(
    first: &Record<'_>,
    second: &Record<'_>,
    from: &DocumentOrder,
    to: &DocumentOrder,
    added_by: &HashMap<NodeId, NodeId>,
) -> bool {
    let removed_anchor =
        |anchor: &NodeId| !to.nodes.contains_key(anchor) && from.contains(second.id, *anchor);
    match (first.change, second.change) {
        (
            Change::Added { .. },
            Change::Added { parent, after, .. } | Change::Moved { parent, after, .. },
        ) => {
            added_by.get(parent) == Some(&first.id)
                || after.is_some_and(|anchor| added_by.get(&anchor) == Some(&first.id))
        }
        (Change::Moved { after, .. }, Change::Removed { .. }) => {
            from.contains(second.id, first.id) || after.as_ref().is_some_and(removed_anchor)
        }
        (
            Change::Moved { parent, .. },
            Change::Added {
                parent: destination,
                after,
                ..
            }
            | Change::Moved {
                parent: destination,
                after,
                ..
            },
        ) => {
            *parent == *destination
                && *after == Some(first.id)
                && from.parent(first.id) != Some(*parent)
                || matches!(second.change, Change::Moved { .. })
                    && from.contains(second.id, first.id)
                    && from.contains(first.id, *destination)
                    && !from.contains(second.id, *parent)
        }
        (Change::Added { after, .. }, Change::Removed { .. }) => {
            after.as_ref().is_some_and(removed_anchor)
        }
        (Change::Removed { .. }, Change::Removed { .. }) => from.contains(second.id, first.id),
        _ => false,
    }
}

#[derive(Default)]
struct DocumentOrder {
    nodes: HashMap<NodeId, Position>,
    next: usize,
}

struct Position {
    start: usize,
    end: usize,
    parent: Option<NodeId>,
}

impl DocumentOrder {
    fn new(model: &PageModel) -> Self {
        let mut order = Self::default();
        order.visit(model.body.id, &model.body.items, None);
        order.visit(model.dialogs.id, &model.dialogs.items, None);
        order
    }

    fn visit(&mut self, id: NodeId, items: &[Item], parent: Option<NodeId>) {
        let start = self.next;
        self.next += 1;
        for item in items {
            let children = match item {
                Item::Block(Block { items, .. }) => items.as_slice(),
                _ => &[],
            };
            self.visit(item.id(), children, Some(id));
        }
        self.nodes.insert(
            id,
            Position {
                start,
                end: self.next,
                parent,
            },
        );
    }

    fn contains(&self, root: NodeId, id: NodeId) -> bool {
        self.nodes
            .get(&root)
            .zip(self.nodes.get(&id))
            .is_some_and(|(root, item)| (root.start..root.end).contains(&item.start))
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes.get(&id).and_then(|position| position.parent)
    }
}
