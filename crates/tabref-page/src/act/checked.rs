use serde_json::json;
use tabref_core::{AppError, Deadline, DeliverySemantics, ErrorCode};

use super::click::click_node;
use super::drawn_element::{DRAWN_LABEL, drawn_element};
use super::read::read_object;
use super::remote_element::with_element;
use super::scroll::NOT_RENDERED;
use crate::{CdpConnection, ElementToken, PageSession};

/// Sets a checkbox, radio button or switch to `checked` by clicking it when
/// its state differs (through the label that draws it when the input itself
/// has no box, as a toggle switch's does), then re-reads the state to
/// confirm. Returns the final state. The node is resolved once for the reads
/// on both sides of the click. A node with no checked state is `ACTION_NOT_SUPPORTED`; a click
/// that does not reach the wanted state (unchecking a radio button) is
/// `ACTION_FAILED`.
pub fn set_checked(
    connection: &mut CdpConnection,
    session: &PageSession,
    token: &ElementToken,
    checked: bool,
    deadline: Deadline,
) -> Result<bool, AppError> {
    with_element(
        connection,
        session,
        token,
        deadline,
        |connection, object| {
            let current = read_object(connection, session, (object, token), deadline)?
                .checked
                .ok_or_else(|| not_checkable(token.backend_node_id))?;
            if current == checked {
                return Ok(current);
            }
            match click_node(connection, session, token, deadline) {
                Ok(_) => {}
                Err(error) if error.kind() == Some(NOT_RENDERED) => {
                    let label =
                        drawn_element(connection, session, (object, DRAWN_LABEL), token, deadline)?
                            .ok_or(error)?;
                    click_node(connection, session, &label, deadline)?;
                }
                Err(error) => return Err(error),
            }
            let after = read_object(connection, session, (object, token), deadline)?.checked;
            if after == Some(checked) {
                return Ok(checked);
            }
            Err(unchanged(token.backend_node_id, checked, after))
        },
    )
}

fn unchanged(backend_node_id: i64, checked: bool, after: Option<bool>) -> AppError {
    AppError::new(
        ErrorCode::ActionFailed,
        format!(
            "DOM node {backend_node_id} did not become {}",
            if checked { "checked" } else { "unchecked" }
        ),
    )
    .with_details(json!({ "kind": "cdp_checked_unchanged", "observed": after }))
    .with_disposition(DeliverySemantics::delivered_unverified())
}

fn not_checkable(backend_node_id: i64) -> AppError {
    AppError::new(
        ErrorCode::ActionNotSupported,
        format!("DOM node {backend_node_id} has no checked state"),
    )
    .with_disposition(DeliverySemantics::not_delivered())
}

#[cfg(test)]
#[path = "checked_tests.rs"]
mod tests;
