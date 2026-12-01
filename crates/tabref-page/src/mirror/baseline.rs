use std::collections::HashSet;

use super::wire::{Batch, Dump, NodeId, Record};

pub(super) struct Baseline {
    doc: String,
    seq: u64,
    ids: HashSet<NodeId>,
}

impl Baseline {
    pub(super) fn new(dump: &Dump) -> Self {
        Self {
            doc: dump.doc.clone(),
            seq: dump.seq,
            ids: dump.nodes.iter().map(|node| node.id).chain([0]).collect(),
        }
    }

    pub(super) fn accepts(&mut self, batch: &Batch) -> bool {
        if self.doc != batch.doc || self.seq >= batch.seq {
            return true;
        }
        let mut introduced = HashSet::new();
        for record in &batch.records {
            let known = |id| self.ids.contains(&id) || introduced.contains(&id);
            match record {
                Record::Children {
                    target,
                    added,
                    removed,
                    prev,
                } => {
                    if !known(*target)
                        || !prev.is_none_or(known)
                        || !removed.iter().copied().all(known)
                    {
                        return false;
                    }
                    introduced.extend(
                        added
                            .iter()
                            .flat_map(|tree| tree.nodes.iter().map(|node| node.id)),
                    );
                }
                Record::Attr { id, .. } | Record::Text { id, .. } | Record::Prop { id, .. } => {
                    if !known(*id) {
                        return false;
                    }
                }
            }
        }
        self.ids.extend(introduced);
        true
    }

    pub(super) fn contains(&self, id: NodeId) -> bool {
        self.ids.contains(&id)
    }
}
