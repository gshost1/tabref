use std::time::Duration;

use serde_json::json;
use tabref_cdp::{is_node_gone, is_protocol_error, is_target_gone, is_timeout, transport_failed};
use tabref_core::{AppError, Deadline, ErrorCode};

use crate::mirror::{missing_context, navigated_or_closed};

use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn keeps_delivery(
        &mut self,
        error: &AppError,
        child_transition: bool,
        deadline: Deadline,
    ) -> bool {
        read_can_keep_delivery(error, self.connection.is_closed(), child_transition)
            && (!is_timeout(error) || self.probe_after_timeout(deadline).is_ok())
    }

    pub(super) fn probe_after_timeout(&mut self, deadline: Deadline) -> Result<(), AppError> {
        let probe = "Browser.getVersion";
        if deadline.is_expired() {
            return Err(transport_failed(
                probe,
                "No time left to confirm the connection",
            ));
        }
        self.connection()
            .call(
                probe,
                json!({}),
                None,
                deadline.capped(Duration::from_millis(250)),
            )
            .map(|_| ())
            .map_err(|error| transport_failed(probe, error.message))
    }
}

pub(super) fn read_can_keep_delivery(
    error: &AppError,
    disconnected: bool,
    child_transition: bool,
) -> bool {
    if disconnected
        || error.code == ErrorCode::WindowNotFound
        || is_target_gone(error)
        || matches!(
            error.kind(),
            Some("cdp_transport_closed" | "cdp_transport_failed")
        )
    {
        return false;
    }
    error.code == ErrorCode::StaleRef
        || is_node_gone(error)
        || (missing_context(error) && !navigated_or_closed(error))
        || is_timeout(error)
        || (child_transition && frame_detached(error))
}

pub(super) fn frame_detached(error: &AppError) -> bool {
    is_protocol_error(error) && error.platform_detail.as_deref() == Some("Frame is detached.")
}

pub(super) fn frame_id(error: &AppError) -> Option<&str> {
    error.details.as_ref()?.get("frame_id")?.as_str()
}

pub(super) fn with_failed_frame(mut error: AppError, frame: &str) -> AppError {
    if frame_detached(&error)
        && let Some(details) = error
            .details
            .as_mut()
            .and_then(serde_json::Value::as_object_mut)
    {
        details.entry("frame_id").or_insert_with(|| json!(frame));
    }
    error
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
