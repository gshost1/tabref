use std::collections::{HashMap, HashSet};

use serde_json::json;
use tabref_cdp::{CdpConnection, is_node_gone};
use tabref_core::{AppError, Deadline, capability, is_ref_able_role_actions};

use crate::mirror::{FrameWorld, Mirror, Node, NodeId};
use crate::tree::{
    ax_value::AxValue,
    cdp_ax_node::CdpAxNode,
    node_actions::actions_of,
    node_states::states_of,
    target_read::parse_nodes,
    web_roles::{is_frame_owner_role, map_cdp_role},
};

use super::replay::{FrameDom, Impact};

#[derive(Default)]
pub(super) struct AxCache {
    pub controls: HashMap<NodeId, AxControl>,
    pub order: Vec<NodeId>,
    backends: HashMap<NodeId, i64>,
}

pub(super) struct AxControl {
    pub role: String,
    pub name: Option<String>,
    pub value: Option<String>,
    pub states: Vec<String>,
    pub clickable: bool,
}

impl AxCache {
    pub fn load(
        conn: &mut CdpConnection,
        mirror: &Mirror,
        world: &FrameWorld,
        dom: &FrameDom,
        deadline: Deadline,
    ) -> Result<Self, AppError> {
        let id = conn.send_raw(
            "Accessibility.getFullAXTree",
            json!({"frameId": world.frame_id}),
            Some(&world.session_id),
            deadline,
        )?;
        let nodes = parse_nodes(conn.reply(id, deadline)?)?;
        let mut cache = Self::default();
        for node in preorder(&nodes) {
            let Some(backend) = node.backend_dom_node_id else {
                continue;
            };
            let control = control(node);
            if control.is_none() && !is_frame_owner_role(&node.raw_role()) {
                continue;
            }
            let id = match mirror.id_of(conn, &world.frame_id, backend, deadline) {
                Ok(id) => id,
                Err(error) if is_node_gone(&error) => None,
                Err(error) => return Err(error),
            };
            if let Some(id) = id.filter(|id| dom.nodes.contains_key(id)) {
                if !cache.backends.contains_key(&id) {
                    cache.order.push(id);
                }
                if let Some(control) = control {
                    cache.controls.insert(id, control);
                }
                cache.backends.insert(id, backend);
            }
        }
        Ok(cache)
    }

    pub fn refresh(
        &mut self,
        (conn, mirror, world): (&mut CdpConnection, &Mirror, &FrameWorld),
        dom: &FrameDom,
        impact: &Impact,
        deadline: Deadline,
    ) -> Result<Vec<NodeId>, AppError> {
        let dirty = self.dirty(dom, impact);
        for id in &impact.removed {
            self.controls.remove(id);
            self.backends.remove(id);
        }
        let mut wanted = Vec::new();
        for &id in &dirty {
            if let Some(backend) = self.backend((conn, mirror, world), id, deadline)? {
                wanted.push((id, backend));
            } else {
                self.controls.remove(&id);
            }
        }
        for wave in wanted.chunks(64) {
            let calls: Vec<_> = wave
                .iter()
                .map(|(_, backend)| {
                    (
                        "Accessibility.getPartialAXTree",
                        json!({"backendNodeId": backend, "fetchRelatives": false}),
                    )
                })
                .collect();
            for ((id, backend), reply) in
                wave.iter()
                    .zip(conn.call_all(&calls, Some(&world.session_id), deadline)?)
            {
                let found = parse_nodes(reply)?
                    .iter()
                    .find(|node| node.backend_dom_node_id == Some(*backend))
                    .and_then(control);
                if let Some(control) = found {
                    self.controls.insert(*id, control);
                } else {
                    self.controls.remove(id);
                }
            }
        }
        self.order.retain(|id| !impact.removed.contains(id));
        Ok(dirty)
    }

    pub fn backend(
        &mut self,
        (conn, mirror, world): (&mut CdpConnection, &Mirror, &FrameWorld),
        id: NodeId,
        deadline: Deadline,
    ) -> Result<Option<i64>, AppError> {
        if let Some(backend) = self.backends.get(&id) {
            return Ok(Some(*backend));
        }
        let Some(object) = mirror.node_object(conn, &world.frame_id, id, deadline)? else {
            return Ok(None);
        };
        if let Ok(release) = conn.send(
            "Runtime.releaseObject",
            json!({"objectId": object.object_id}),
            Some(&world.session_id),
            deadline,
        ) {
            conn.abandon(release);
        }
        self.backends.insert(id, object.backend_node_id);
        Ok(Some(object.backend_node_id))
    }

    fn dirty(&self, dom: &FrameDom, impact: &Impact) -> Vec<NodeId> {
        let candidate = |id: &NodeId| {
            dom.nodes
                .get(id)
                .is_some_and(|node| candidate(node) || self.controls.contains_key(id))
        };
        let mut dirty = HashSet::new();
        let mut labels = HashSet::new();
        for id in impact.touched.iter().chain(&impact.added) {
            let mut at = Some(*id);
            while let Some(id) = at {
                if candidate(&id) {
                    dirty.insert(id);
                }
                if let Some(node) = dom.nodes.get(&id) {
                    labels.extend(node.attrs.get("id").map(String::as_str));
                    if node.tag.as_deref() == Some("label") {
                        labels.extend(node.attrs.get("for").map(String::as_str));
                    }
                }
                at = dom.parents.get(&id).copied();
            }
        }
        if !labels.is_empty() {
            dirty.extend(
                dom.nodes
                    .values()
                    .filter(|node| {
                        candidate(&node.id)
                            && (node
                                .attrs
                                .get("id")
                                .is_some_and(|id| labels.contains(id.as_str()))
                                || ["aria-labelledby", "aria-describedby"].iter().any(|attr| {
                                    node.attrs.get(*attr).is_some_and(|ids| {
                                        ids.split_ascii_whitespace().any(|id| labels.contains(id))
                                    })
                                }))
                    })
                    .map(|node| node.id),
            );
        }
        let mut sorted: Vec<_> = dirty.into_iter().collect();
        sorted.sort_unstable();
        sorted
    }
}

fn preorder(nodes: &[CdpAxNode]) -> Vec<&CdpAxNode> {
    let children: HashSet<_> = nodes.iter().flat_map(|node| &node.child_ids).collect();
    let by_id: HashMap<_, _> = nodes.iter().map(|node| (&node.node_id, node)).collect();
    let mut pending: Vec<_> = nodes
        .iter()
        .rev()
        .filter(|node| !children.contains(&node.node_id))
        .collect();
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    while let Some(node) = pending.pop() {
        if seen.insert(&node.node_id) {
            ordered.push(node);
            pending.extend(
                node.child_ids
                    .iter()
                    .rev()
                    .filter_map(|id| by_id.get(id).copied()),
            );
        }
    }
    ordered
}

fn candidate(node: &Node) -> bool {
    matches!(
        node.tag.as_deref(),
        Some("button" | "a" | "input" | "select" | "textarea" | "option" | "summary" | "td" | "th")
    ) || ["role", "contenteditable", "onclick"]
        .iter()
        .any(|attr| node.attrs.contains_key(*attr))
}

fn control(node: &CdpAxNode) -> Option<AxControl> {
    if node.ignored {
        return None;
    }
    let raw = node.raw_role();
    let role = map_cdp_role(&raw);
    let actions = actions_of(role, node);
    is_ref_able_role_actions(role, &actions).then(|| AxControl {
        role: role.into(),
        name: node.text.name.as_ref().and_then(AxValue::as_text),
        value: node.text.value.as_ref().and_then(AxValue::as_text),
        states: states_of(node),
        clickable: role != "cell" && actions.iter().any(|action| action == capability::CLICK),
    })
}
