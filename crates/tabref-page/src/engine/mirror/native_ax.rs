use std::collections::HashSet;

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, is_node_gone};
use tabref_core::{AppError, Deadline};

use crate::mirror::{FrameWorld, Node, NodeId};
use crate::secret_value::hide_bullet_runs;
use crate::tree::cdp_ax_node::CdpAxNode;

use super::{AxCache, AxControl, FrameDom, control, full_tree, preorder, with_failed_frame};

impl AxCache {
    pub(super) fn refresh_native(
        &mut self,
        (conn, world, deadline): (&mut CdpConnection, &FrameWorld, Deadline),
        dom: &FrameDom,
        dirty: &[NodeId],
        nodes: Option<&[CdpAxNode]>,
    ) -> Result<(), AppError> {
        let hosts: Vec<_> = dirty
            .iter()
            .filter_map(|id| {
                let result = native_kind(dom.nodes.get(id)?, self.controls.get(id)?)?;
                Some((*id, self.backends[id], result))
            })
            .collect();
        for id in dirty {
            self.native.remove(id);
        }
        if hosts.is_empty() {
            return Ok(());
        }
        let owned;
        let nodes = if let Some(nodes) = nodes {
            nodes
        } else {
            owned = full_tree(conn, world, deadline)?;
            &owned
        };
        let ordered = preorder(nodes);
        for (id, backend, combobox) in hosts {
            let data = match conn.call(
                "DOM.describeNode",
                json!({"backendNodeId": backend, "depth": -1, "pierce": true}),
                Some(&world.session_id),
                deadline,
            ) {
                Ok(data) => data,
                Err(error) if is_node_gone(&error) => continue,
                Err(error) => return Err(with_failed_frame(error, &world.frame_id)),
            };
            let ua = ua_nodes(&data["node"]);
            let refs = ordered
                .iter()
                .filter_map(|node| {
                    let backend = node.backend_dom_node_id.filter(|id| ua.contains(id))?;
                    let mut ax = control(node, false)?;
                    let role = ax.role.as_str();
                    if !(if combobox {
                        matches!(role, "group" | "statictext")
                    } else {
                        matches!(role, "incrementor" | "button")
                    }) {
                        return None;
                    }
                    ax.name = ax.name.map(|name| hide_bullet_runs(&name));
                    ax.value = ax.value.map(|value| hide_bullet_runs(&value));
                    Some((backend, ax))
                })
                .collect();
            self.native.insert(id, refs);
        }
        Ok(())
    }
}

fn native_kind(element: &Node, ax: &AxControl) -> Option<bool> {
    if element.tag.as_deref() != Some("input") || element.is_secret() {
        return None;
    }
    match ax.role.as_str() {
        "datefield" | "timefield" => Some(false),
        "combobox" => Some(true),
        _ => None,
    }
}

fn ua_nodes(host: &Value) -> HashSet<i64> {
    let mut pending: Vec<_> = host["shadowRoots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|root| root["shadowRootType"] == "user-agent")
        .collect();
    let mut ids = HashSet::new();
    while let Some(node) = pending.pop() {
        ids.extend(node["backendNodeId"].as_i64());
        pending.extend(node["children"].as_array().into_iter().flatten());
    }
    ids
}
