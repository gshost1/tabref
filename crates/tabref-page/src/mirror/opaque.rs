use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::json;
use tabref_cdp::CdpConnection;
use tabref_core::{AppError, Deadline};

use super::observer::{FrameWorld, Mirror};
use super::wire::{Dump, MirrorEvent, MirrorEventKind, NodeId, NodeKind, Record};

const MAX_SUBTREE_NODES: usize = 32;
const MAX_SUBTREE_PROBES: usize = 8;

impl Mirror {
    pub(super) fn remember_dump(
        &mut self,
        world: &FrameWorld,
        dump: &mut Dump,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) {
        self.record_baseline(&world.frame_id, dump);
        dump.opaque = opaque_hosts(conn, world, 0, deadline).unwrap_or_default();
        dump.opaque
            .retain(|id| self.baseline_contains(&world.frame_id, *id));
        if !dump.opaque.is_empty() {
            self.enqueue(world.event(MirrorEventKind::Opaque {
                doc: dump.doc.clone(),
                ids: dump.opaque.clone(),
            }));
        }
    }

    pub(super) fn report_added_opaque(
        &self,
        conn: &mut CdpConnection,
        events: &mut Vec<MirrorEvent>,
        deadline: Deadline,
    ) {
        let deadline = deadline.capped(Duration::from_millis(100));
        let mut probes = MAX_SUBTREE_PROBES;
        let mut output = Vec::with_capacity(events.len());
        for event in events.drain(..) {
            let opaque = if let MirrorEventKind::Batch(batch) = &event.kind
                && let Ok(world) = self.world(&event.frame_id)
                && world.session_id == event.session_id
                && self.is_current_document(&event.frame_id, &batch.doc)
            {
                let mut ids = BTreeSet::new();
                for record in &batch.records {
                    if let Record::Children { added, .. } = record {
                        for subtree in added {
                            if probes == 0 || deadline.is_expired() {
                                break;
                            }
                            if subtree.nodes.len() <= MAX_SUBTREE_NODES
                                && subtree
                                    .nodes
                                    .first()
                                    .is_some_and(|node| node.k == NodeKind::El)
                            {
                                probes -= 1;
                                ids.extend(
                                    opaque_hosts(conn, world, subtree.root, deadline)
                                        .unwrap_or_default(),
                                );
                            }
                        }
                    }
                }
                (!ids.is_empty()).then(|| {
                    world.event(MirrorEventKind::Opaque {
                        doc: batch.doc.clone(),
                        ids: ids.into_iter().collect(),
                    })
                })
            } else {
                None
            };
            output.push(event);
            output.extend(opaque);
        }
        *events = output;
    }
}

fn opaque_hosts(
    conn: &mut CdpConnection,
    world: &FrameWorld,
    id: NodeId,
    deadline: Deadline,
) -> Result<Vec<NodeId>, AppError> {
    let Some(object_id) = world.object(conn, id, deadline)? else {
        return Ok(Vec::new());
    };
    let reply = world.call(
        conn,
        "DOM.describeNode",
        json!({
            "objectId": object_id, "depth": -1, "pierce": true
        }),
        deadline,
    );
    world.release(conn, &object_id, deadline);
    let reply = reply?;
    let mut pending = vec![&reply["node"]];
    let mut ids = Vec::new();
    while let Some(node) = pending.pop() {
        if let Some(children) = node["children"].as_array() {
            pending.extend(children);
        }
        if let Some(shadows) = node["shadowRoots"].as_array() {
            for shadow in shadows {
                match shadow["shadowRootType"].as_str() {
                    Some("open") => pending.push(shadow),
                    Some("closed") => {
                        if let Some(backend) = node["backendNodeId"].as_i64()
                            && let Some(id) = world.id_of(conn, backend, deadline)?
                        {
                            ids.push(id);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}
