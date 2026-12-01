use std::collections::HashSet;
use std::time::{Duration, Instant};

use serde_json::json;
use tabref_cdp::is_timeout;
use tabref_core::contract::{Deadline, StateWait, TabId, Target, WaitFor, WaitOutcome};
use tabref_core::{AppError, DeliverySemantics, ErrorCode};

use super::LegacyEngine;
use super::events::download_event;
use super::resolve::RefResolution;
use crate::{
    LocateIntent, PageSession, next_download_event, wait_for_state, wait_for_text, wait_for_url,
};

impl LegacyEngine<'_> {
    pub(super) fn wait_on(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        let page = self.attach(tab, deadline)?;
        match condition {
            WaitFor::Text(text) => {
                if !wait_for_text(self.connection, &page, &text, true, deadline)? {
                    return Err(timed_out(&format!("text {text:?} to appear"), deadline));
                }
                Ok(WaitOutcome::Text { held: true })
            }
            WaitFor::Gone(text) => {
                if !wait_for_text(self.connection, &page, &text, false, deadline)? {
                    return Err(timed_out(&format!("text {text:?} to go"), deadline));
                }
                Ok(WaitOutcome::Gone { held: true })
            }
            WaitFor::Url(part) => {
                let url =
                    wait_for_url(self.connection, &page, &part, deadline)?.ok_or_else(|| {
                        timed_out(&format!("the address to contain {part:?}"), deadline)
                    })?;
                Ok(WaitOutcome::Url(Some(url)))
            }
            WaitFor::Idle => {
                wait_idle(self.connection, &page, deadline)?;
                Ok(WaitOutcome::Idle { held: true })
            }
            WaitFor::Element { target, state } => {
                let label = match &target {
                    Target::Id(_) => "{ref}".to_owned(),
                    Target::Locate(locator) => locator.describe(),
                    _ => return Err(super::refusals::target_kind()),
                };
                let target = match target {
                    Target::Id(id) => self
                        .resolve_id(tab, id, RefResolution::AllowHidden, deadline, None)
                        .and_then(|token| {
                            let page = self.attach(&token.target_id, deadline)?;
                            Ok((page, token))
                        }),
                    Target::Locate(_) => self
                        .resolve_control(tab, &target, (LocateIntent::Read, false), deadline, None)
                        .map(|target| (target.page, target.token)),
                    _ => return Err(super::refusals::target_kind()),
                };
                let (page, token) = match target {
                    Ok(target) => target,
                    Err(error)
                        if state.absent()
                            && matches!(
                                error.code,
                                ErrorCode::StaleRef | ErrorCode::ElementNotFound
                            ) =>
                    {
                        return Ok(WaitOutcome::Element(StateWait {
                            held: true,
                            now: "gone".into(),
                        }));
                    }
                    Err(error) => return Err(error),
                };
                let outcome = wait_for_state(self.connection, &page, &token, &state, deadline)?;
                if !outcome.held {
                    let state = state.describe();
                    return Err(timed_out(&format!("{label} to be {state}"), deadline)
                        .with_details(json!({
                            "kind": "wait_timeout", "state": state, "now": outcome.now,
                        })));
                }
                Ok(WaitOutcome::Element(outcome))
            }
            WaitFor::Download => self.wait_download(tab, deadline),
        }
    }

    fn wait_download(&mut self, tab: &TabId, deadline: Deadline) -> Result<WaitOutcome, AppError> {
        crate::enable_downloads(self.connection, self.download_folder.as_deref(), deadline)?;
        loop {
            if let Some(done) = self
                .downloads
                .iter()
                .find(|record| !record.running() && !self.reported_downloads.contains(&record.guid))
            {
                self.reported_downloads.insert(done.guid.clone());
                return Ok(WaitOutcome::Download(Some(download_event(done))));
            }
            let before = self.downloads.clone();
            if !next_download_event(self.connection, &mut self.downloads, deadline)? {
                return Err(AppError::timeout(format!(
                    "no download started or finished within {} ms",
                    deadline.elapsed().as_millis()
                ))
                .with_suggestion(
                    "Click the control that starts the download first, or pass a longer --timeout",
                )
                .with_details(
                    json!({ "kind": "download_timeout", "timeout_ms": deadline.timeout_ms() }),
                ));
            }
            self.record_download_changes(tab, &before);
        }
    }

    pub(super) fn record_download_changes(
        &mut self,
        tab: &TabId,
        before: &[crate::DownloadRecord],
    ) {
        let events: Vec<_> = self
            .downloads
            .iter()
            .filter(|record| !before.contains(record))
            .map(download_event)
            .collect();
        for event in events {
            self.record_event(tab, event);
        }
    }
}

fn wait_idle(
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

fn timed_out(condition: &str, deadline: Deadline) -> AppError {
    AppError::timeout(format!(
        "waited {} ms for {condition}",
        deadline.elapsed().as_millis()
    ))
    .with_details(json!({ "kind": "wait_timeout" }))
    .with_disposition(DeliverySemantics::not_delivered())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tabref_cdp::ScriptedTransport;
    use tabref_core::ErrorCode;
    use tabref_core::contract::{ElementState, Engine, NodeId, Target, WaitFor};

    use super::super::action_tests::engine_with_id;
    use crate::CdpConnection;
    use crate::act::act_fixture::{deadline, proven, resolved, session};

    #[test]
    fn download_wait_propagates_a_rejected_download_policy() {
        let transport = ScriptedTransport::new().expect_error(
            "Browser.setDownloadBehavior",
            -32000,
            "Download behavior rejected",
        );
        let sent = transport.sent_log();
        let mut connection = CdpConnection::new(transport.boxed());
        let error = engine_with_id(&mut connection)
            .wait(&session().target_id, WaitFor::Download, deadline())
            .unwrap_err();
        assert!(tabref_cdp::is_protocol_error(&error));
        assert!(
            error
                .platform_detail
                .as_deref()
                .unwrap()
                .contains("Download behavior rejected")
        );
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0]["params"],
            json!({"behavior":"default","eventsEnabled":true})
        );
    }

    #[test]
    fn id_wait_timeouts_use_the_full_ref_placeholder_for_every_state() {
        for state in [
            ElementState::Enabled,
            ElementState::Visible,
            ElementState::Hidden,
            ElementState::Gone,
            ElementState::Value("ready".into()),
        ] {
            let mut transport = resolved(proven(ScriptedTransport::new()));
            if matches!(state, ElementState::Value(_)) {
                transport = transport.expect(
                    "Runtime.callFunctionOn",
                    json!({"result":{"value":{"secret":{"inputType":"text"}}}}),
                );
            }
            let transport = transport
                .expect(
                    "Runtime.callFunctionOn",
                    json!({"result":{"value":{"held":false,"now":"visible"}}}),
                )
                .expect("Runtime.releaseObject", json!({}));
            let mut connection = CdpConnection::new(transport.boxed());
            let label = state.describe();
            let error = engine_with_id(&mut connection)
                .wait(
                    &session().target_id,
                    WaitFor::Element {
                        target: Target::Id(NodeId(9)),
                        state,
                    },
                    deadline(),
                )
                .unwrap_err();
            assert_eq!(error.code, ErrorCode::Timeout);
            assert!(
                error
                    .message
                    .ends_with(&format!(" ms for {{ref}} to be {label}"))
            );
            assert_eq!(
                error.details,
                Some(json!({"kind":"wait_timeout","state":label,"now":"visible"}))
            );
        }
    }
}
