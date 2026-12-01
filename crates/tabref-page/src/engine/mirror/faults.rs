use serde_json::json;
use tabref_core::{Deadline, contract::TabId};

use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn fault_after_dispatch(&mut self, tab: &TabId, deadline: Deadline) {
        let point = std::env::var("TABREF_FAULT").unwrap_or_default();
        let Some(fault) = point.strip_prefix("after_dispatch:") else {
            return;
        };
        let _ = self.connection.with_tab(tab, |connection, page, _, _| {
            let detach = |connection: &mut tabref_cdp::CdpConnection| {
                let _ = connection.call(
                    "Target.detachFromTarget",
                    json!({"sessionId": page.session_id}),
                    None,
                    deadline,
                );
            };
            match fault {
                "close_tab" => {
                    if tabref_cdp::close_target(connection, tab, deadline).is_ok() {
                        connection.disconnect();
                    }
                }
                "detach" => detach(connection),
                "navigate" => {
                    if connection
                        .call(
                            "Page.navigate",
                            json!({"url": "about:blank"}),
                            Some(&page.session_id),
                            deadline,
                        )
                        .is_ok()
                    {
                        detach(connection);
                    }
                }
                "drop_socket" => connection.disconnect(),
                _ => {}
            }
        });
    }
}
