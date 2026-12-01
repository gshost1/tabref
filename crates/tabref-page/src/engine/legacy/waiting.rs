use serde_json::json;
use tabref_core::contract::{Deadline, StateWait, TabId, Target, WaitFor, WaitOutcome};
use tabref_core::{AppError, ErrorCode};

use super::super::shared::refusals::target_kind;
use super::super::shared::waiting::{timed_out, wait_idle};
use super::LegacyEngine;
use super::events::download_event;
use super::resolve::RefResolution;
use crate::{LocateIntent, next_download_event, wait_for_state, wait_for_text, wait_for_url};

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
                    Target::Id(_) => "that element".to_owned(),
                    Target::Locate(locator) => locator.describe(),
                    _ => return Err(target_kind()),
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
                    _ => return Err(target_kind()),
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
        self.enable_action_downloads(deadline)?;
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
