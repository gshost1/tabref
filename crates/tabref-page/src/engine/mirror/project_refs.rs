use std::collections::{HashMap, HashSet, hash_map::Entry};

use tabref_core::{
    AppError,
    contract::{NodeId, RefNode},
};

use crate::mirror::NodeId as DomId;

use super::super::ax::AxControl;
use super::{Input, Kind, MirrorModelStore, Projection, flat_children};

pub(in super::super) type RefEntry = (DomId, Option<RefNode>);

impl Projection {
    pub fn refs(
        &mut self,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
    ) -> Result<Vec<RefEntry>, AppError> {
        let current: HashSet<_> = input
            .ax
            .native
            .values()
            .flatten()
            .map(|(backend, _)| *backend)
            .collect();
        self.native_ids.retain(|backend, id| {
            let kept = current.contains(backend);
            if !kept {
                ids.retire_id(input.tab, *id);
            }
            kept
        });
        let mut refs = Vec::new();
        for dom in dom_order(input) {
            let node = match input.ax.controls.get(&dom) {
                Some(ax) => Some(entry(self.id(dom, Kind::Control, input, ids)?, ax)),
                None => None,
            };
            refs.push((dom, node));
            for (backend, ax) in input.ax.native.get(&dom).into_iter().flatten() {
                let id = match self.native_ids.entry(*backend) {
                    Entry::Occupied(entry) => *entry.get(),
                    Entry::Vacant(entry) => {
                        *entry.insert(ids.allocate_frame_id(input.tab, input.frame)?)
                    }
                };
                refs.push((dom, Some(entry(id, ax))));
            }
        }
        Ok(refs)
    }

    pub fn native_backend(&self, id: NodeId) -> Option<i64> {
        self.native_ids
            .iter()
            .find_map(|(&backend, &native)| (id == native).then_some(backend))
    }

    pub fn native_id(&self, backend: i64) -> Option<NodeId> {
        self.native_ids.get(&backend).copied()
    }
}

fn entry(id: NodeId, ax: &AxControl) -> RefNode {
    RefNode {
        id,
        role: ax.role.clone(),
        name: ax.name.clone().filter(|name| !name.is_empty()),
    }
}

fn dom_order(input: &Input<'_>) -> Vec<DomId> {
    let known: HashSet<_> = input.ax.order.iter().copied().collect();
    let retained = |id| {
        input.ax.controls.contains_key(&id)
            || input
                .dom
                .nodes
                .get(&id)
                .is_some_and(|node| matches!(node.tag.as_deref(), Some("iframe" | "frame")))
    };
    let mut added_after = HashMap::<_, Vec<_>>::new();
    let mut stack: Vec<_> = input.dom.roots.iter().rev().copied().collect();
    let mut preceding = None;
    while let Some(id) = stack.pop() {
        let Some(node) = input.dom.nodes.get(&id) else {
            continue;
        };
        stack.extend(flat_children(node).into_iter().rev());
        if retained(id) {
            if known.contains(&id) {
                preceding = Some(id);
            } else {
                added_after.entry(preceding).or_default().push(id);
            }
        }
    }
    let mut order = added_after.remove(&None).unwrap_or_default();
    for id in input.ax.order.iter().copied().filter(|&id| retained(id)) {
        order.push(id);
        order.extend(added_after.remove(&Some(id)).into_iter().flatten());
    }
    order
}
