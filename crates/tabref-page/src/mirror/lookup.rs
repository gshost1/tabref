use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tabref_cdp::CdpConnection;
use tabref_core::{AppError, Deadline};

use super::injection::{OBSERVER, check_evaluation};
use super::observer::{FrameWorld, Mirror};
use super::wire::{Dump, Facts, NodeId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeObject {
    pub object_id: String,
    pub backend_node_id: i64,
}

impl Mirror {
    pub fn dump(
        &mut self,
        conn: &mut CdpConnection,
        frame: &str,
        max_nodes: Option<usize>,
        deadline: Deadline,
    ) -> Result<Dump, AppError> {
        let world = self.world(frame)?.clone();
        let limit = max_nodes.map_or_else(String::new, |max| max.to_string());
        let encoded: String = world.read(
            conn,
            &format!("JSON.stringify({OBSERVER}.dump({limit}))"),
            deadline,
        )?;
        let mut dump: Dump = serde_json::from_str(&encoded).map_err(|error| {
            AppError::internal("Invalid mirror dump").with_platform_detail(error.to_string())
        })?;
        self.remember_dump(&world, &mut dump, conn, deadline);
        Ok(dump)
    }

    pub fn facts(
        &self,
        conn: &mut CdpConnection,
        frame: &str,
        ids: &[NodeId],
        deadline: Deadline,
    ) -> Result<Vec<Facts>, AppError> {
        self.world(frame)?
            .read(conn, &format!("{OBSERVER}.facts({})", json!(ids)), deadline)
    }

    pub fn flush(
        &self,
        conn: &mut CdpConnection,
        frame: &str,
        deadline: Deadline,
    ) -> Result<u64, AppError> {
        self.world(frame)?
            .read(conn, &format!("{OBSERVER}.flush()"), deadline)
    }

    pub(crate) fn flush_coverage(
        &self,
        conn: &mut CdpConnection,
        frame: &str,
        deadline: Deadline,
    ) -> Result<(u64, u32), AppError> {
        self.world(frame)?
            .read(conn, &format!("{OBSERVER}.flushCoverage()"), deadline)
    }

    pub(crate) fn look_coverage(
        &self,
        conn: &mut CdpConnection,
        frame: &str,
        deadline: Deadline,
    ) -> Result<(u64, u32, bool), AppError> {
        self.world(frame)?
            .read(conn, &format!("{OBSERVER}.lookCoverage()"), deadline)
    }

    pub fn node_object(
        &self,
        conn: &mut CdpConnection,
        frame: &str,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<Option<NodeObject>, AppError> {
        let world = self.world(frame)?;
        let Some(object_id) = world.object(conn, id, deadline)? else {
            return Ok(None);
        };
        let reply = world.call(
            conn,
            "DOM.describeNode",
            json!({ "objectId": object_id }),
            deadline,
        );
        if reply.is_err() {
            world.release(conn, &object_id, deadline);
        }
        let backend_node_id = reply?
            .pointer("/node/backendNodeId")
            .and_then(Value::as_i64);
        let Some(backend_node_id) = backend_node_id else {
            world.release(conn, &object_id, deadline);
            return Err(AppError::internal("Mirror node has no backend ID"));
        };
        Ok(Some(NodeObject {
            object_id,
            backend_node_id,
        }))
    }

    pub fn id_of(
        &self,
        conn: &mut CdpConnection,
        frame: &str,
        backend_node_id: i64,
        deadline: Deadline,
    ) -> Result<Option<NodeId>, AppError> {
        self.world(frame)?.id_of(conn, backend_node_id, deadline)
    }

    pub fn frame_owner(
        &self,
        conn: &mut CdpConnection,
        parent: &str,
        child: &str,
        deadline: Deadline,
    ) -> Result<Option<NodeId>, AppError> {
        let world = self.world(parent)?;
        let reply = world.call(
            conn,
            "DOM.getFrameOwner",
            json!({ "frameId": child }),
            deadline,
        )?;
        match reply["backendNodeId"].as_i64() {
            Some(id) => world.id_of(conn, id, deadline),
            None => Ok(None),
        }
    }
}

impl FrameWorld {
    pub(crate) fn node_backends(
        &self,
        conn: &mut CdpConnection,
        ids: &[NodeId],
        deadline: Deadline,
    ) -> Result<Vec<(NodeId, i64)>, AppError> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let group = "tabref-mirror-backends";
        let session = Some(self.session_id.as_str());
        let result = (|| {
            let calls: Vec<_> = ids
                .iter()
                .map(|id| {
                    (
                        "Runtime.evaluate",
                        json!({
                            "expression": format!("{OBSERVER}.node({id})"),
                            "contextId": self.context_id,
                            "objectGroup": group,
                        }),
                    )
                })
                .collect();
            let mut found = Vec::new();
            for (&id, reply) in ids.iter().zip(conn.call_all(&calls, session, deadline)?) {
                check_evaluation(&reply)?;
                if let Some(object) = reply.pointer("/result/objectId").and_then(Value::as_str) {
                    found.push((id, ("DOM.describeNode", json!({"objectId": object}))));
                }
            }
            let (ids, calls): (Vec<_>, Vec<_>) = found.into_iter().unzip();
            Ok(ids
                .into_iter()
                .zip(conn.call_all(&calls, session, deadline)?)
                .filter_map(|(id, reply)| {
                    Some((id, reply.pointer("/node/backendNodeId")?.as_i64()?))
                })
                .collect())
        })();
        if let Ok(release) = conn.send(
            "Runtime.releaseObjectGroup",
            json!({"objectGroup": group}),
            session,
            deadline,
        ) {
            conn.abandon(release);
        }
        result
    }

    pub(super) fn call(
        &self,
        conn: &mut CdpConnection,
        method: &str,
        params: Value,
        deadline: Deadline,
    ) -> Result<Value, AppError> {
        conn.call(method, params, Some(&self.session_id), deadline)
    }

    fn evaluate(
        &self,
        conn: &mut CdpConnection,
        expression: &str,
        by_value: bool,
        deadline: Deadline,
    ) -> Result<Value, AppError> {
        let reply = self.call(
            conn,
            "Runtime.evaluate",
            json!({
                "expression": expression, "contextId": self.context_id, "returnByValue": by_value
            }),
            deadline,
        )?;
        check_evaluation(&reply)?;
        Ok(reply)
    }

    pub(crate) fn read<T: DeserializeOwned>(
        &self,
        conn: &mut CdpConnection,
        expression: &str,
        deadline: Deadline,
    ) -> Result<T, AppError> {
        let mut reply = self.evaluate(conn, expression, true, deadline)?;
        serde_json::from_value(reply["result"]["value"].take()).map_err(|error| {
            AppError::internal("Invalid mirror helper reply")
                .with_platform_detail(error.to_string())
        })
    }

    pub(super) fn object(
        &self,
        conn: &mut CdpConnection,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<Option<String>, AppError> {
        let reply = self.evaluate(conn, &format!("{OBSERVER}.node({id})"), false, deadline)?;
        Ok(reply
            .pointer("/result/objectId")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    pub(super) fn release(&self, conn: &mut CdpConnection, object_id: &str, deadline: Deadline) {
        if let Ok(id) = conn.send(
            "Runtime.releaseObject",
            json!({ "objectId": object_id }),
            Some(&self.session_id),
            deadline,
        ) {
            conn.abandon(id);
        }
    }

    pub(super) fn id_of(
        &self,
        conn: &mut CdpConnection,
        backend_node_id: i64,
        deadline: Deadline,
    ) -> Result<Option<NodeId>, AppError> {
        let resolved = self.call(
            conn,
            "DOM.resolveNode",
            json!({
                "backendNodeId": backend_node_id, "executionContextId": self.context_id
            }),
            deadline,
        )?;
        let Some(object) = resolved.pointer("/object/objectId").and_then(Value::as_str) else {
            return Ok(None);
        };
        let result = self.call(
            conn,
            "Runtime.callFunctionOn",
            json!({
                "objectId": object,
                "functionDeclaration": format!("function() {{ return {OBSERVER}.idOf(this); }}"),
                "returnByValue": true
            }),
            deadline,
        );
        self.release(conn, object, deadline);
        let reply = result?;
        check_evaluation(&reply)?;
        Ok(reply.pointer("/result/value").and_then(Value::as_u64))
    }
}
