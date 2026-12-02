use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::json;
use tabref_cdp::is_timeout;
use tabref_core::{AppError, Deadline, DeliverySemantics};

use crate::PageSession;

pub(in crate::engine) fn wait_idle(
    connection: &mut crate::CdpConnection,
    page: &PageSession,
    deadline: Deadline,
) -> Result<(), AppError> {
    const QUIET: Duration = Duration::from_millis(500);
    connection.call(
        "Network.enable",
        json!({}),
        Some(&page.session_id),
        deadline,
    )?;
    let mut pending = HashSet::new();
    let mut quiet_since = Instant::now();
    loop {
        if pending.is_empty() && quiet_since.elapsed() >= QUIET {
            return Ok(());
        }
        if deadline.is_expired() {
            return Err(timed_out("the network to go quiet", deadline));
        }
        let window = if pending.is_empty() {
            QUIET.saturating_sub(quiet_since.elapsed())
        } else {
            deadline.remaining()
        };
        let event = connection.wait_for_event(
            |event| {
                event.session_id.as_ref() == Some(&page.session_id)
                    && event.method.starts_with("Network.")
            },
            deadline.capped(window),
        );
        let event = match event {
            Ok(event) => event,
            Err(error) if is_timeout(&error) => continue,
            Err(error) => return Err(error),
        };
        let id = event.params["requestId"].as_str().unwrap_or_default();
        match event.method.as_str() {
            "Network.requestWillBeSent" => {
                pending.insert(id.to_owned());
            }
            "Network.loadingFinished" | "Network.loadingFailed"
                if pending.remove(id) && pending.is_empty() =>
            {
                quiet_since = Instant::now();
            }
            _ => {}
        }
    }
}

pub(in crate::engine) fn timed_out(condition: &str, deadline: Deadline) -> AppError {
    AppError::timeout(format!(
        "waited {} ms for {condition}",
        deadline.elapsed().as_millis()
    ))
    .with_details(json!({ "kind": "wait_timeout" }))
    .with_disposition(DeliverySemantics::not_delivered())
}
