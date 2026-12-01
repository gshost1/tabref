use std::collections::{HashMap, HashSet};

use tabref_core::contract::{Change, NodeId};

use super::{Entry, format::equal_content};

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
