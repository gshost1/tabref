use serde_json::json;
use tabref_cdp::CdpConnection;
use tabref_core::{AppError, Deadline};

use super::observer::{FrameWorld, Mirror};
use super::pierced::pierced_reply;
use super::wire::{Dump, MirrorEventKind, NodeId, Resync};

const CLOSED_SHADOW_DEPTH: u64 = 64;

impl Mirror {
    pub(super) fn remember_dump(
        &mut self,
        world: &FrameWorld,
        dump: &mut Dump,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) {
        self.record_baseline(&world.frame_id, dump);
        let reason = match opaque_hosts(conn, world, deadline) {
            Ok((ids, truncated)) => {
                dump.opaque = ids;
                dump.opaque
                    .retain(|id| self.baseline_contains(&world.frame_id, *id));
                truncated.then_some("shadow_subtree_coverage")
            }
            Err(_) => Some("shadow_dump_unreadable"),
        };
        if let Some(reason) = reason {
            self.enqueue(world.event(MirrorEventKind::ShadowCoverage(Resync {
                doc: dump.doc.clone(),
                seq: dump.seq,
                reason: reason.to_owned(),
            })));
        }
    }
}

fn opaque_hosts(
    conn: &mut CdpConnection,
    world: &FrameWorld,
    deadline: Deadline,
) -> Result<(Vec<NodeId>, bool), AppError> {
    let object_id = world
        .object(conn, 0, deadline)?
        .ok_or_else(|| AppError::internal("Shadow scan has no document object"))?;
    let reply = conn
        .send_raw_deep(
            "DOM.describeNode",
            json!({"objectId": object_id, "depth": CLOSED_SHADOW_DEPTH, "pierce": true}),
            Some(&world.session_id),
            deadline,
        )
        .and_then(|id| conn.reply(id, deadline));
    world.release(conn, &object_id, deadline);
    let shadows = pierced_reply(reply?)?;
    let mut ids = Vec::new();
    for backend in shadows.closed {
        if let Some(id) = world.id_of(conn, backend, deadline)? {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok((ids, shadows.truncated))
}
