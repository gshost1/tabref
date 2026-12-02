use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

use tabref_core::contract::{Block, Change, Item, NodeId, PageModel};

#[derive(Default)]
struct Index<'a> {
    entries: HashMap<NodeId, Entry<'a>>,
    order: Vec<NodeId>,
}

struct Entry<'a> {
    item: Option<&'a Item>,
    block: Option<&'a Block>,
    parent: Option<NodeId>,
    after: Option<NodeId>,
    start: usize,
    end: usize,
}

impl<'a> Index<'a> {
    fn new(model: &'a PageModel) -> Self {
        let mut index = Self::default();
        for root in [&model.body, &model.dialogs] {
            index.visit(root.id, None, Some(root), (None, None));
        }
        index
    }

    fn visit(
        &mut self,
        id: NodeId,
        item: Option<&'a Item>,
        block: Option<&'a Block>,
        (parent, after): (Option<NodeId>, Option<NodeId>),
    ) {
        let start = self.order.len();
        self.order.push(id);
        if let Some(block) = block {
            let mut anchor = None;
            for child in &block.items {
                let child_block = match child {
                    Item::Block(block) => Some(block),
                    _ => None,
                };
                self.visit(child.id(), Some(child), child_block, (Some(id), anchor));
                anchor = Some(child.id());
            }
        }
        let end = self.order.len();
        self.entries.insert(
            id,
            Entry {
                item,
                block,
                parent,
                after,
                start,
                end,
            },
        );
    }

    fn contains(&self, root: NodeId, child: NodeId) -> bool {
        self.entries
            .get(&root)
            .zip(self.entries.get(&child))
            .is_some_and(|(root, child)| (root.start..root.end).contains(&child.start))
    }
}

pub(super) fn diff(from: &PageModel, to: &PageModel, cap: usize) -> Option<Vec<Change>> {
    if from.body.id != to.body.id || from.dialogs.id != to.dialogs.id {
        return None;
    }
    let old = Index::new(from);
    let new = Index::new(to);
    let mut pending = Vec::new();
    let mut added_by = HashMap::new();
    let mut moved = HashSet::new();
    let mut kept = HashMap::new();
    for id in &new.order {
        let now = &new.entries[id];
        if let Some(was) = old.entries.get(id) {
            if let Some(parent) = now.parent {
                let should_move = was.parent != Some(parent)
                    || kept.get(&parent).is_some_and(|prev| *prev > was.start);
                if should_move {
                    moved.insert(*id);
                    pending.push((
                        *id,
                        Change::Moved {
                            id: *id,
                            parent,
                            after: now.after,
                        },
                    ));
                } else {
                    kept.insert(parent, was.start);
                }
            }
            if !edits(*id, was, now, &mut pending) {
                return None;
            }
        } else if let (Some(parent), Some(item)) = (now.parent, now.item)
            && old.entries.contains_key(&parent)
        {
            let root = *id;
            let item = prune(
                item,
                |id| !old.entries.contains_key(&id),
                |id| {
                    added_by.insert(id, root);
                },
            );
            pending.push((
                *id,
                Change::Added {
                    parent,
                    after: now.after,
                    item,
                },
            ));
        }
        if pending.len() > cap {
            return None;
        }
    }
    for id in &old.order {
        let was = &old.entries[id];
        if let (Some(parent), Some(item)) = (was.parent, was.item)
            && !new.entries.contains_key(id)
            && new.entries.contains_key(&parent)
        {
            let item = prune(item, |id| !moved.contains(&id), |_| {});
            pending.push((*id, Change::Removed { id: *id, item }));
            if pending.len() > cap {
                return None;
            }
        }
    }

    let mut records = Vec::new();
    if from.title != to.title {
        records.push(Change::Title {
            old: from.title.clone(),
            new: to.title.clone(),
        });
    }
    if from.url != to.url {
        records.push(Change::Url {
            old: from.url.clone(),
            new: to.url.clone(),
        });
    }
    order(pending, &old, &new, &added_by, &mut records)?;
    if from.frames != to.frames || from.truncated != to.truncated || from.ref_order != to.ref_order
    {
        records.push(Change::Meta {
            frames: to.frames.clone(),
            truncated: to.truncated.clone(),
            ref_order: to.ref_order.clone(),
        });
    }
    (records.len() <= cap).then_some(records)
}

fn prune(item: &Item, keep: impl Fn(NodeId) -> bool, mut visit: impl FnMut(NodeId)) -> Item {
    fn walk(item: &Item, keep: &impl Fn(NodeId) -> bool, visit: &mut impl FnMut(NodeId)) -> Item {
        visit(item.id());
        if let Item::Block(block) = item {
            Item::Block(Block {
                id: block.id,
                kind: block.kind.clone(),
                key: block.key.clone(),
                label: block.label.clone(),
                stable: block.stable.clone(),
                rows_below: block.rows_below,
                items: block
                    .items
                    .iter()
                    .filter(|child| keep(child.id()))
                    .map(|child| walk(child, keep, visit))
                    .collect(),
            })
        } else {
            item.clone()
        }
    }
    walk(item, &keep, &mut visit)
}

fn edits(
    id: NodeId,
    old: &Entry<'_>,
    new: &Entry<'_>,
    pending: &mut Vec<(NodeId, Change)>,
) -> bool {
    let mut push = |change| pending.push((id, change));
    match (old.block, new.block, old.item, new.item) {
        (Some(a), Some(b), _, _) => {
            if a.kind != b.kind
                || a.key != b.key
                || a.label != b.label
                || a.stable != b.stable
                || a.rows_below != b.rows_below
            {
                push(Change::BlockMeta {
                    id,
                    kind: b.kind.clone(),
                    key: b.key.clone(),
                    label: b.label.clone(),
                    stable: b.stable.clone(),
                    rows_below: b.rows_below,
                });
            }
        }
        (_, _, Some(Item::Text { text: a, .. }), Some(Item::Text { text: b, .. })) => {
            if a != b {
                push(Change::Text {
                    id,
                    old: a.clone(),
                    new: b.clone(),
                });
            }
        }
        (_, _, Some(Item::Control(a)), Some(item @ Item::Control(b))) => {
            if a.stable != b.stable
                || a.role != b.role
                || a.name != b.name
                || a.href != b.href
                || a.options != b.options
                || a.clickable != b.clickable
                || a.addressable != b.addressable
            {
                push(Change::Replaced {
                    id,
                    item: item.clone(),
                });
            } else {
                if a.value != b.value {
                    push(Change::Value {
                        id,
                        old: a.value.clone(),
                        new: b.value.clone(),
                    });
                }
                if a.states != b.states {
                    push(Change::States {
                        id,
                        added: b
                            .states
                            .iter()
                            .filter(|state| !a.states.contains(state))
                            .cloned()
                            .collect(),
                        removed: a
                            .states
                            .iter()
                            .filter(|state| !b.states.contains(state))
                            .cloned()
                            .collect(),
                    });
                }
            }
        }
        (_, _, Some(Item::Break { .. }), Some(Item::Break { .. })) => {}
        _ => return false,
    }
    true
}

fn order(
    records: Vec<(NodeId, Change)>,
    old: &Index<'_>,
    new: &Index<'_>,
    added_by: &HashMap<NodeId, NodeId>,
    output: &mut Vec<Change>,
) -> Option<()> {
    let mut next = vec![Vec::new(); records.len()];
    let mut incoming = vec![0; records.len()];
    let mut ready = BinaryHeap::new();
    let keys: Vec<_> = records
        .iter()
        .map(|(id, change)| {
            let (index, kind) = match change {
                Change::Added { .. } => (new, 0),
                Change::Removed { .. } => (old, 1),
                Change::Moved { .. } => (new, 2),
                Change::Text { .. } => (new, 3),
                Change::Value { .. } => (new, 4),
                Change::States { .. } => (new, 5),
                Change::Replaced { .. } => (new, 6),
                _ => (new, 7),
            };
            (index.entries[id].start, kind)
        })
        .collect();
    for (a, first) in records.iter().enumerate() {
        for (b, second) in records.iter().enumerate() {
            if a != b && precedes(first, second, old, new, added_by) {
                next[a].push(b);
                incoming[b] += 1;
            }
        }
    }
    for (i, &count) in incoming.iter().enumerate() {
        if count == 0 {
            ready.push(Reverse((keys[i], i)));
        }
    }
    let mut records: Vec<_> = records
        .into_iter()
        .map(|(_, record)| Some(record))
        .collect();
    for _ in 0..records.len() {
        let Reverse((_, i)) = ready.pop()?;
        output.push(records[i].take()?);
        for &j in &next[i] {
            incoming[j] -= 1;
            if incoming[j] == 0 {
                ready.push(Reverse((keys[j], j)));
            }
        }
    }
    Some(())
}

fn precedes(
    (a, first): &(NodeId, Change),
    (b, second): &(NodeId, Change),
    old: &Index<'_>,
    new: &Index<'_>,
    added_by: &HashMap<NodeId, NodeId>,
) -> bool {
    let removed_anchor =
        |anchor: &NodeId| !new.entries.contains_key(anchor) && old.contains(*b, *anchor);
    match (first, second) {
        (
            Change::Added { .. },
            Change::Added { parent, after, .. } | Change::Moved { parent, after, .. },
        ) => {
            added_by.get(parent) == Some(a)
                || after.is_some_and(|anchor| added_by.get(&anchor) == Some(a))
        }
        (Change::Moved { after, .. }, Change::Removed { .. }) => {
            old.contains(*b, *a) || after.as_ref().is_some_and(removed_anchor)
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
            *parent == *destination && *after == Some(*a) && old.entries[a].parent != Some(*parent)
                || matches!(second, Change::Moved { .. })
                    && old.contains(*b, *a)
                    && old.contains(*a, *destination)
                    && !old.contains(*b, *parent)
        }
        (Change::Added { after, .. }, Change::Removed { .. }) => {
            after.as_ref().is_some_and(removed_anchor)
        }
        (Change::Removed { .. }, Change::Removed { .. }) => old.contains(*b, *a),
        _ => false,
    }
}
