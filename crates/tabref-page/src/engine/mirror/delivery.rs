use tabref_cdp::{is_node_gone, is_protocol_error, is_target_gone, is_timeout};
use tabref_core::{AppError, ErrorCode};

use crate::mirror::missing_context;

use super::MirrorEngine;

impl MirrorEngine {
    pub(super) fn keeps_delivery(&self, error: &AppError, child_transition: bool) -> bool {
        keeps_delivery(error, self.connection.is_closed(), child_transition)
    }
}

fn keeps_delivery(error: &AppError, disconnected: bool, child_transition: bool) -> bool {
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
        || missing_context(error)
        || is_timeout(error)
        || (child_transition && frame_detached(error))
}

pub(super) fn frame_detached(error: &AppError) -> bool {
    is_protocol_error(error) && error.platform_detail.as_deref() == Some("Frame is detached.")
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod tests;
