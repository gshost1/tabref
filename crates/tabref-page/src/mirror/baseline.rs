use std::collections::HashSet;

use super::wire::{Batch, Dump, NodeId, Record};

pub(super) struct Baseline {
    doc: String,
    seq: u64,
    ids: HashSet<NodeId>,
    truncated: bool,
}

impl Baseline {
    pub(super) fn new(dump: &Dump) -> Self {
        Self {
            doc: dump.doc.clone(),
            seq: dump.seq,
            ids: dump.nodes.iter().map(|node| node.id).chain([0]).collect(),
            truncated: dump.nodes_left != 0,
        }
    }

    pub(super) fn accepts(&mut self, batch: &Batch) -> bool {
        if self.doc != batch.doc || self.seq >= batch.seq || self.truncated {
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
                Record::Facts { changed } => {
                    if !changed.iter().all(|fact| known(fact.0)) {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_truncated_dumps_allow_unknown_ids() -> Result<(), serde_json::Error> {
        let mut dump: Dump = serde_json::from_value(json!({
            "doc":"d", "seq":1, "url":"about:blank", "roots":[], "nodes":[], "nodes_left":0
        }))?;
        let batch = serde_json::from_value(json!({
            "doc":"d", "seq":2, "v":1, "url":"about:blank",
            "records":[{"t":"text","id":1,"text":"outside the dump"}]
        }))?;
        assert!(!Baseline::new(&dump).accepts(&batch));
        dump.nodes_left = 1;
        assert!(Baseline::new(&dump).accepts(&batch));
        Ok(())
    }
}
