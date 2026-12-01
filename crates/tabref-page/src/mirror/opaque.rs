use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::json;
use tabref_cdp::{CdpConnection, CdpEvent};
use tabref_core::{AppError, Deadline};

use super::injection::{OBSERVER, check_evaluation};
use super::observer::{FrameWorld, Mirror};
use super::pierced::pierced_reply;
use super::wire::{Dump, MirrorEvent, MirrorEventKind, NodeId, NodeKind, Record, Resync};

const MAX_SUBTREE_NODES: usize = 32;
const MAX_SUBTREE_PROBES: usize = 8;

const SHADOW_WALK_BUDGET: Duration = Duration::from_millis(50);

impl Mirror {
    pub(super) fn track_document(
        &mut self,
        conn: &mut CdpConnection,
        session: &str,
        deadline: Deadline,
    ) {
        let Ok(shadows) = conn
            .recover_binding_document(session, deadline)
            .and_then(|reply| pierced_reply(reply, true))
        else {
            self.report_unreadable_shadow_reply(session);
            return;
        };
        if shadows.truncated {
            self.report_shadow_coverage(session, "shadow_subtree_coverage");
        }
        let walk = deadline.capped(SHADOW_WALK_BUDGET);
        let mut complete = !shadows.incomplete;
        if !shadows.open.is_empty() {
            let worlds = self.frames().filter(|world| world.session_id == session);
            for world in worlds {
                let ms = walk.remaining_ms();
                if ms == 0 || !reconcile_open(conn, world, walk, ms) {
                    complete = false;
                    break;
                }
            }
        }
        for backend in shadows.closed {
            if walk.is_expired() {
                complete = false;
                break;
            }
            if self
                .observe_shadow_host(conn, session, (backend, "closed"), walk)
                .is_err()
            {
                complete = false;
            }
        }
        if !complete {
            self.report_shadow_coverage(
                session,
                if walk.is_expired() {
                    "shadow_retrack_budget"
                } else {
                    "shadow_host_unreadable"
                },
            );
        }
    }

    pub(super) fn on_shadow(
        &mut self,
        conn: &mut CdpConnection,
        session: &str,
        event: &CdpEvent,
        deadline: Deadline,
    ) {
        if event.method == "DOM.shadowRootPopped" {
            self.report_shadow_coverage(session, "shadow_root_popped");
            return;
        }
        let result = self.observe_shadow(conn, session, event, deadline);
        if result.is_err() {
            self.report_shadow_coverage(session, "shadow_host_unreadable");
        }
    }

    fn observe_shadow(
        &mut self,
        conn: &mut CdpConnection,
        session: &str,
        event: &CdpEvent,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let kind = match event.params["root"]["shadowRootType"].as_str() {
            Some(kind @ ("open" | "closed")) => kind,
            Some("user-agent") => return Ok(()),
            _ => {
                return Err(AppError::internal(
                    "Shadow event has no recognized root type",
                ));
            }
        };
        let host_id = event.params["hostId"]
            .as_i64()
            .ok_or_else(|| AppError::internal("Shadow event has no host ID"))?;
        let reply = conn.call(
            "DOM.describeNode",
            json!({"nodeId":host_id}),
            Some(session),
            deadline,
        )?;
        let backend = reply["node"]["backendNodeId"]
            .as_i64()
            .ok_or_else(|| AppError::internal("Shadow host has no backend ID"))?;
        self.observe_shadow_host(conn, session, (backend, kind), deadline)
    }

    fn observe_shadow_host(
        &mut self,
        conn: &mut CdpConnection,
        session: &str,
        (backend, kind): (i64, &str),
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let mut found = false;
        for world in self
            .frames()
            .filter(|world| world.session_id == session)
            .cloned()
            .collect::<Vec<_>>()
        {
            let Ok(Some(id)) = world.shadow_host_id(conn, backend, deadline) else {
                continue;
            };
            found = true;
            if kind == "open" {
                track_open(conn, &world, id, deadline)?;
            } else {
                let doc = self
                    .current_document(&world.frame_id)
                    .unwrap_or_default()
                    .to_owned();
                self.enqueue(world.event(MirrorEventKind::Opaque { doc, ids: vec![id] }));
            }
        }
        if !found {
            return Err(AppError::internal("Shadow host has no observer ID"));
        }
        Ok(())
    }

    pub(super) fn report_shadow_coverage(&mut self, session: &str, reason: &str) {
        let events = self
            .frames()
            .filter(|world| world.session_id == session)
            .map(|world| {
                world.event(MirrorEventKind::ShadowCoverage(
                    self.shadow_resync(&world.frame_id, reason),
                ))
            })
            .collect::<Vec<_>>();
        for event in events {
            self.enqueue(event);
        }
    }

    pub(super) fn remember_dump(
        &mut self,
        world: &FrameWorld,
        dump: &mut Dump,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) {
        self.record_baseline(&world.frame_id, dump);
        let reason = match opaque_hosts(conn, world, 0, deadline) {
            Ok((ids, truncated)) => {
                dump.opaque = ids;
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
            let mut incomplete = false;
            let opaque = if let MirrorEventKind::Batch(batch) = &event.kind
                && let Ok(world) = self.world(&event.frame_id)
                && world.session_id == event.session_id
                && self.is_current_document(&event.frame_id, &batch.doc)
            {
                let mut ids = BTreeSet::new();
                for record in &batch.records {
                    if let Record::Children { added, .. } = record {
                        for subtree in added {
                            if subtree
                                .nodes
                                .first()
                                .is_some_and(|node| node.k == NodeKind::El)
                            {
                                if probes == 0
                                    || deadline.is_expired()
                                    || subtree.nodes.len() > MAX_SUBTREE_NODES
                                {
                                    incomplete = true;
                                    continue;
                                }
                                probes -= 1;
                                match opaque_hosts(conn, world, subtree.root, deadline) {
                                    Ok((hosts, truncated)) => {
                                        ids.extend(hosts);
                                        incomplete |= truncated;
                                    }
                                    Err(_) => incomplete = true,
                                }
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
            let coverage = incomplete.then(|| MirrorEvent {
                session_id: event.session_id.clone(),
                frame_id: event.frame_id.clone(),
                kind: MirrorEventKind::ShadowCoverage(
                    self.shadow_resync(&event.frame_id, "shadow_subtree_coverage"),
                ),
            });
            output.push(event);
            output.extend(opaque);
            output.extend(coverage);
        }
        *events = output;
    }
}

fn opaque_hosts(
    conn: &mut CdpConnection,
    world: &FrameWorld,
    id: NodeId,
    deadline: Deadline,
) -> Result<(Vec<NodeId>, bool), AppError> {
    let Some(object_id) = world.object(conn, id, deadline)? else {
        return Err(AppError::internal("Shadow scan has no node object"));
    };
    let tracking = track_subtree(conn, world, &object_id, deadline);
    let reply = conn
        .send_raw(
            "DOM.describeNode",
            json!({
                "objectId": object_id, "depth": CdpConnection::BINDING_DOM_DEPTH, "pierce": true
            }),
            Some(&world.session_id),
            deadline,
        )
        .and_then(|id| conn.reply(id, deadline))
        .and_then(|reply| pierced_reply(reply, false));
    world.release(conn, &object_id, deadline);
    tracking?;
    let shadows = reply?;
    if shadows.incomplete {
        return Err(AppError::internal(
            "Pierced DOM reply has an unresolved shadow host",
        ));
    }
    if id != 0 {
        for backend in shadows.open {
            if let Some(id) = world.id_of(conn, backend, deadline)? {
                track_open(conn, world, id, deadline)?;
            }
        }
    }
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

fn track_subtree(
    conn: &mut CdpConnection,
    world: &FrameWorld,
    object_id: &str,
    deadline: Deadline,
) -> Result<(), AppError> {
    let reply = world.call(
        conn,
        "DOM.requestNode",
        json!({"objectId":object_id}),
        deadline,
    )?;
    let id = reply["nodeId"]
        .as_i64()
        .filter(|id| *id != 0)
        .ok_or_else(|| AppError::internal("Added subtree has no frontend node ID"))?;
    world.call(
        conn,
        "DOM.requestChildNodes",
        json!({"nodeId":id,"depth":CdpConnection::BINDING_DOM_DEPTH,"pierce":true}),
        deadline,
    )?;
    Ok(())
}

fn track_open(
    conn: &mut CdpConnection,
    world: &FrameWorld,
    id: NodeId,
    deadline: Deadline,
) -> Result<(), AppError> {
    let reply = world.call(
        conn,
        "Runtime.evaluate",
        json!({
            "expression": format!("{OBSERVER}.trackShadow({OBSERVER}.node({id}))"),
            "contextId": world.context_id,
        }),
        deadline,
    )?;
    check_evaluation(&reply)
}

fn reconcile_open(
    conn: &mut CdpConnection,
    world: &FrameWorld,
    deadline: Deadline,
    ms: u64,
) -> bool {
    world
        .call(
            conn,
            "Runtime.evaluate",
            json!({
                "expression": format!("{OBSERVER}.reconcileShadows({ms})"),
                "contextId": world.context_id,
                "returnByValue": true,
                "timeout": ms,
            }),
            deadline,
        )
        .is_ok_and(|reply| {
            reply
                .pointer("/result/value")
                .and_then(serde_json::Value::as_bool)
                == Some(true)
        })
}
