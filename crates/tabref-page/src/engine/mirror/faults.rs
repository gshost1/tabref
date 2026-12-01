use serde_json::json;
use tabref_core::{Deadline, contract::TabId};

use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn fault_after_dispatch(&mut self, tab: &TabId, deadline: Deadline) -> bool {
        let Some(point) = std::env::var_os("TABREF_FAULT") else {
            return false;
        };
        let fault = point
            .to_str()
            .and_then(|point| point.strip_prefix("after_dispatch:"));
        let applied = self.connection.with_tab(tab, |connection, page, _, _| {
            let detach = |connection: &mut tabref_cdp::CdpConnection| {
                let _ = connection.call(
                    "Target.detachFromTarget",
                    json!({"sessionId": page.session_id}),
                    None,
                    deadline,
                );
            };
            match fault {
                Some("close_tab") => {
                    if tabref_cdp::close_target(connection, tab, deadline).is_ok() {
                        connection.disconnect();
                    }
                }
                Some("detach") => detach(connection),
                Some("navigate") => {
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
                Some("drop_socket") => connection.disconnect(),
                _ => return false,
            }
            true
        });
        match applied {
            Some(true) => return true,
            Some(false) => eprintln!("TABREF_FAULT: unknown fault point"),
            None => eprintln!("TABREF_FAULT: target tab is not held"),
        }
        false
    }
}
