use serde_json::json;
use tabref_core::{AppError, Deadline, contract::TabId};

use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn fault_after_dispatch(
        &mut self,
        tab: &TabId,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let point = std::env::var("TABREF_FAULT").unwrap_or_default();
        let Some(fault) = point.strip_prefix("after_dispatch:") else {
            return Ok(());
        };
        self.connection
            .with_tab(tab, |connection, page, _, _| {
                match fault {
                    "close_tab" => tabref_cdp::close_target(connection, tab, deadline)?,
                    "detach" => {
                        connection.call(
                            "Target.detachFromTarget",
                            json!({"sessionId": page.session_id}),
                            None,
                            deadline,
                        )?;
                    }
                    "navigate" => {
                        connection.call(
                            "Page.navigate",
                            json!({"url": "about:blank"}),
                            Some(&page.session_id),
                            deadline,
                        )?;
                    }
                    "drop_socket" => {
                        connection.disconnect();
                        return Err(tabref_cdp::transport_closed(
                            "Injected CDP disconnect after dispatch",
                        ));
                    }
                    _ => return Ok(()),
                }
                Err(AppError::internal("Injected fault after dispatch")
                    .with_details(json!({"fault": fault})))
            })
            .ok_or_else(|| AppError::stale_ref(tab))?
    }
}
