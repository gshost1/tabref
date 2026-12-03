use serde_json::json;
use tabref_cdp::{BindingEvent, CdpConnection, is_protocol_error, is_target_gone};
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
        self.refresh_cleanup_worlds(conn);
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
            for identifier in self.injection.scripts.remove(session).into_iter().flatten() {
                record(conn.call(
                    "Page.removeScriptToEvaluateOnNewDocument",
                    json!({"identifier":identifier}),
                    Some(session),
                    deadline,
                ));
            }
            self.refresh_cleanup_worlds(conn);
            for world in self.frames().filter(|world| world.session_id == session) {
                record(conn.call(
                    "Runtime.evaluate",
                    json!({
                        "expression":format!("{OBSERVER}?.stop()"), "contextId":world.context_id,
                    }),
                    Some(session),
                    deadline,
                ).or_else(|error| if missing_context(&error) { Ok(serde_json::Value::Null) } else { Err(error) }));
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

    fn refresh_cleanup_worlds(&mut self, conn: &mut CdpConnection) {
        for event in conn.take_binding_events(self.binding_name()) {
            if let BindingEvent::Lifecycle(event) = event {
                self.update_worlds(&event);
            }
        }
    }
}

/// A read whose document was replaced while it ran. Chrome reports a commit
/// that lands during an in-flight `Runtime.evaluate` as "Inspected target
/// navigated or closed"; a real close shows up on the next read as a detached
/// session, so the next sync still fails then.
pub(crate) fn missing_context(error: &AppError) -> bool {
    is_protocol_error(error)
        && error.platform_detail.as_deref().is_some_and(|detail| {
            detail.starts_with("Cannot find context")
                || detail.starts_with("Execution context was destroyed")
                || navigated_or_closed_detail(detail)
        })
}

/// Chrome's answer to a read whose target either committed a navigation or
/// closed. It can't tell the two apart, so it never proves delivery alone.
pub(crate) fn navigated_or_closed(error: &AppError) -> bool {
    is_protocol_error(error)
        && error
            .platform_detail
            .as_deref()
            .is_some_and(navigated_or_closed_detail)
}

fn navigated_or_closed_detail(detail: &str) -> bool {
    detail.starts_with("Inspected target navigated or closed")
}
