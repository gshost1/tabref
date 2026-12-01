use serde_json::json;
use tabref_cdp::{CdpConnection, is_target_gone};
use tabref_core::{AppError, Deadline};

use super::Mirror;
use crate::mirror::injection::{AUTO_ATTACH, OBSERVER};

impl Mirror {
    /// Stops observation and restores legacy auto-attach on this connection.
    /// Call before dropping the mirror when the CDP connection will be reused.
    pub fn uninstall(
        mut self,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        self.cleanup(conn, deadline)
    }

    pub(super) fn cleanup(
        &mut self,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let Some(root) = self.root_session.take() else {
            return Ok(());
        };
        let mut first = conn.poll_pending(deadline).err();
        let mut record = |result: Result<_, AppError>| {
            if let Err(error) = result
                && !is_target_gone(&error)
            {
                first.get_or_insert(error);
            }
        };
        let binding = self.binding_name().to_owned();
        let attachments = conn.binding_attachments(&binding);
        let sessions = attachments
            .iter()
            .rev()
            .filter_map(|(event, _)| event.params["sessionId"].as_str())
            .chain(std::iter::once(root.as_str()));
        for session in sessions {
            for world in self.frames().filter(|world| world.session_id == session) {
                record(conn.call(
                    "Runtime.evaluate",
                    json!({
                        "expression":format!("{OBSERVER}?.stop()"), "contextId":world.context_id,
                    }),
                    Some(session),
                    deadline,
                ));
            }
            if let Some(identifier) = self.injection.scripts.remove(session) {
                record(conn.call(
                    "Page.removeScriptToEvaluateOnNewDocument",
                    json!({"identifier":identifier}),
                    Some(session),
                    deadline,
                ));
                record(conn.call("DOM.disable", json!({}), Some(session), deadline));
            }
            record(conn.call(
                "Runtime.removeBinding",
                json!({"name":binding}),
                Some(session),
                deadline,
            ));
            for (event, _) in conn.binding_attachments(&binding) {
                if event.session_id.as_deref() == Some(session)
                    && event.params["waitingForDebugger"] == true
                    && let Some(child) = event.params["sessionId"].as_str()
                {
                    record(conn.call(
                        "Runtime.runIfWaitingForDebugger",
                        json!({}),
                        Some(child),
                        deadline,
                    ));
                }
            }
            record(conn.call(
                AUTO_ATTACH,
                json!({
                    "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true
                }),
                Some(session),
                deadline,
            ));
        }
        conn.unregister_binding(&binding);
        first.map_or(Ok(()), Err)
    }
}
