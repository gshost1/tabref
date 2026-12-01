use std::collections::{HashMap, HashSet};

use tabref_core::contract::{Change, Item, NodeId};

use super::{
    Entry, Kind, Line, RecordContext, block_name, format::equal_content, label, quoted_label,
};

pub(super) struct MoveGroup {
    pub(super) first: usize,
    pub(super) count: usize,
    pub(super) visible: bool,
}

impl RecordContext<'_> {
    pub(super) fn move_ids(&self, position: usize, record: &Change) -> Option<(NodeId, NodeId)> {
        self.folded_moves.get(&position).copied().or(match record {
            Change::Moved { id, parent, .. } => Some((*id, *parent)),
            _ => None,
        })
    }

    pub(super) fn group_moves(&mut self, records: &[Change]) {
        for (position, record) in records.iter().enumerate() {
            let Some((id, parent)) = self.move_ids(position, record) else {
                continue;
            };
            let visible = self.cut_for(id, Some(parent)).is_none();
            let group = self.moves.entry(parent).or_insert(MoveGroup {
                first: position,
                count: 0,
                visible: false,
            });
            group.count += 1;
            group.visible |= visible;
        }
    }

    pub(super) fn moved(&mut self, position: usize, id: NodeId, parent: NodeId) -> Option<Line> {
        let parent = self.current.get(&parent)?.block?;
        let group = self.moves.get(&parent.id)?;
        let count = group.count;
        if count > 1 {
            if position != group.first {
                return None;
            }
            let items: Vec<_> = parent
                .items
                .iter()
                .filter(|item| !matches!(item, Item::Break { .. }))
                .collect();
            let first = items
                .iter()
                .take(3)
                .filter_map(|item| self.limited_item(item, true, 40))
                .collect::<Vec<_>>();
            let ids = items.iter().take(3).map(|item| item.id()).collect();
            Some(Line::change(
                format!(
                    "~ {} reordered: {count} of {} items moved; now first: {}",
                    block_name(parent),
                    items.len(),
                    first.join(", ")
                ),
                ids,
                count,
                Kind::Moved,
            ))
        } else {
            let item = self.current.get(&id)?.item?;
            Some(Line::change(
                format!(
                    "~ moved {} to {}",
                    self.item(item, true)?,
                    quoted_label(label(parent))
                ),
                vec![id],
                1,
                Kind::Moved,
            ))
        }
    }
}

type FoldedMoves = HashMap<usize, (NodeId, NodeId)>;

pub(super) fn fold_pairs(
    records: &[Change],
    before: &HashMap<NodeId, Entry<'_>>,
) -> (FoldedMoves, HashSet<usize>) {
    let mut folded = HashMap::new();
    let mut skipped = HashSet::new();
    let mut matched = HashSet::new();
    for (position, record) in records.iter().enumerate() {
        let Change::Removed { id, item } = record else {
            continue;
        };
        let Some(parent) = before.get(id).and_then(|entry| entry.parent) else {
            continue;
        };
        let found = records
            .iter()
            .enumerate()
            .find_map(|(index, candidate)| match candidate {
                Change::Added {
                    parent: destination,
                    item: added,
                    ..
                } if *destination == parent.id
                    && !matched.contains(&index)
                    && equal_content(item, added) =>
                {
                    Some((index, added.id()))
                }
                _ => None,
            });
        if let Some((index, to)) = found {
            matched.insert(index);
            folded.insert(position.min(index), (to, parent.id));
            skipped.insert(position.max(index));
        }
    }
    (folded, skipped)
}
