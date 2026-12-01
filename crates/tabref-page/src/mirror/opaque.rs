use std::collections::BTreeSet;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpEvent};
use tabref_core::{AppError, Deadline};

use super::injection::{OBSERVER, check_evaluation};
use super::observer::{FrameWorld, Mirror};
use super::wire::{Dump, MirrorEvent, MirrorEventKind, NodeId, NodeKind, Record, Resync};

const MAX_SUBTREE_NODES: usize = 32;
const MAX_SUBTREE_PROBES: usize = 8;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PiercedNode {
    backend_node_id: Option<i64>,
    node_type: Option<u8>,
    shadow_root_type: Option<String>,
    content_document: Option<Box<PiercedNode>>,
    #[serde(default)]
    children: Vec<PiercedNode>,
    #[serde(default)]
    shadow_roots: Vec<PiercedNode>,
}

#[derive(Deserialize)]
struct PiercedReply {
    root: Option<PiercedNode>,
    node: Option<PiercedNode>,
}

fn pierced_reply(reply: Value) -> Result<PiercedReply, AppError> {
    #[derive(Deserialize)]
    struct Envelope {
        result: PiercedReply,
    }
    reply
        .as_str()
        .and_then(|text| serde_json::from_str::<Envelope>(text).ok())
        .map(|envelope| envelope.result)
        .ok_or_else(|| AppError::internal("Unreadable pierced DOM reply"))
}

impl Mirror {
    pub(super) fn track_document(
        &mut self,
        conn: &mut CdpConnection,
        session: &str,
        deadline: Deadline,
    ) {
        let Some(root) = conn
            .recover_binding_document(session, deadline)
            .and_then(pierced_reply)
            .ok()
            .and_then(|reply| reply.root)
            .filter(|root| root.node_type == Some(9))
        else {
            self.invalidate_shadow_tracking(session, "shadow_document_unreadable");
            return;
        };
        let mut pending = vec![&root];
        let mut incomplete = false;
        while let Some(node) = pending.pop() {
            pending.extend(&node.children);
            if let Some(document) = node.content_document.as_deref() {
                pending.push(document);
            }
            for shadow in &node.shadow_roots {
                let kind = match shadow.shadow_root_type.as_deref() {
                    Some(kind @ ("open" | "closed")) => kind,
                    Some("user-agent") => continue,
                    _ => {
                        incomplete = true;
                        continue;
                    }
                };
                if kind == "open" {
                    pending.push(shadow);
                }
                if !node.backend_node_id.is_some_and(|backend| {
                    self.observe_shadow_host(conn, session, (backend, kind), deadline)
                        .is_ok()
                }) {
                    incomplete = true;
                }
            }
        }
        if incomplete {
            self.report_shadow_coverage(session, "shadow_host_unreadable");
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
            self.invalidate_shadow_tracking(session, "shadow_host_unreadable");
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
        if events.is_empty() {
            self.enqueue(MirrorEvent {
                session_id: session.to_owned(),
                frame_id: String::new(),
                kind: MirrorEventKind::ShadowCoverage(self.shadow_resync("", reason)),
            });
        }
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
        match opaque_hosts(conn, world, 0, deadline) {
            Ok(ids) => dump.opaque = ids,
            Err(_) => {
                self.schedule_shadow_tracking(&world.session_id);
                self.enqueue(world.event(MirrorEventKind::ShadowCoverage(Resync {
                    doc: dump.doc.clone(),
                    seq: dump.seq,
                    reason: "shadow_dump_unreadable".to_owned(),
                })));
            }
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
                                    Ok(hosts) => ids.extend(hosts),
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
) -> Result<Vec<NodeId>, AppError> {
    let Some(object_id) = world.object(conn, id, deadline)? else {
        return Ok(Vec::new());
    };
    let tracking = track_subtree(conn, world, &object_id, deadline);
    let reply = conn
        .send_raw(
            "DOM.describeNode",
            json!({
                "objectId": object_id, "depth": -1, "pierce": true
            }),
            Some(&world.session_id),
            deadline,
        )
        .and_then(|id| conn.reply(id, deadline))
        .and_then(pierced_reply);
    world.release(conn, &object_id, deadline);
    tracking?;
    let root = reply?
        .node
        .ok_or_else(|| AppError::internal("Pierced DOM reply has no node"))?;
    let mut pending = vec![&root];
    let mut ids = Vec::new();
    while let Some(node) = pending.pop() {
        pending.extend(&node.children);
        for shadow in &node.shadow_roots {
            match shadow.shadow_root_type.as_deref() {
                Some("open") => {
                    pending.push(shadow);
                    if id != 0
                        && let Some(backend) = node.backend_node_id
                        && let Some(id) = world.id_of(conn, backend, deadline)?
                    {
                        track_open(conn, world, id, deadline)?;
                    }
                }
                Some("closed") => {
                    if let Some(backend) = node.backend_node_id
                        && let Some(id) = world.id_of(conn, backend, deadline)?
                    {
                        ids.push(id);
                    }
                }
                _ => {}
            }
        }
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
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
        json!({"nodeId":id,"depth":-1,"pierce":true}),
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
