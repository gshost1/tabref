use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::contract::{
    Action, ActionOutcome, ChangeSet, Coverage, Deadline, Delivery, Event, NodeId, Readback,
    Refusal, Settle, SettleEnd, Since, TabId, Target, redact_url,
};
use tabref_core::{AppError, DeliverySemantics, ErrorCode};

use super::LegacyEngine;
use super::events::dialog_event;
use super::id::element_id;
use super::queries::millis;
use super::refusals::{refusal, uncertain};
use crate::{
    ActionNeed, ElementToken, LocateIntent, PageInfo, PageSession, WatchedAction, click_times,
    enable_downloads, fill, follow_late_navigation, locate, note_downloads, read_element,
    select_option, snapshot_page_within_budget, wait_actionable,
};

pub(super) struct Resolved {
    pub(super) token: ElementToken,
    pub(super) page: PageSession,
    id: NodeId,
    subject: String,
}

impl LegacyEngine<'_> {
    pub(super) fn resolve(
        &mut self,
        tab: &TabId,
        target: Target,
        intent: LocateIntent,
        deadline: Deadline,
    ) -> Result<Resolved, AppError> {
        let (id, token, subject) = match target {
            Target::Id(id) => (
                id,
                self.element(tab, id, deadline)?,
                "that element".to_owned(),
            ),
            Target::Locate(locator) => {
                let page = self.attach(tab, deadline)?;
                let snapshot = snapshot_page_within_budget(self.connection, &page, deadline)?;
                let found = locate(&snapshot.tree, &locator, intent)?;
                let mut subject = found.name.map_or_else(
                    || found.role.clone(),
                    |name| format!("{} {name:?}", found.role),
                );
                if let Some(scope) = &locator.scope {
                    subject.push_str(&format!(" {} {scope:?}", locator.scope_kind.keyword()));
                }
                (element_id(&found.token, "control"), found.token, subject)
            }
        };
        let page = self.attach(&token.target_id, deadline)?;
        Ok(Resolved {
            token,
            page,
            id,
            subject,
        })
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn perform(
        &mut self,
        tab: &TabId,
        target: Target,
        action: Action,
        deadline: Deadline,
    ) -> Result<ActionOutcome, Refusal> {
        if deadline.is_expired() {
            return Err(refusal(deadline.timeout_error()));
        }
        let (intent, need) = match &action {
            Action::Click { count: 1..=3 } => (LocateIntent::Click, ActionNeed::Click),
            Action::Click { .. } => {
                return Err(refusal(AppError::invalid_args(
                    "click count must be between 1 and 3",
                )));
            }
            Action::Fill { .. } => (LocateIntent::Fill, ActionNeed::Fill),
            Action::Select { .. } => (LocateIntent::Select, ActionNeed::Select),
            _ => {
                return Err(refusal(AppError::new(
                    ErrorCode::ActionNotSupported,
                    "This action is not yet available through LegacyEngine",
                )));
            }
        };
        let by_id = matches!(target, Target::Id(_));
        let target = self
            .resolve(tab, target, intent, deadline)
            .map_err(refusal)?;
        match wait_actionable(self.connection, &target.page, &target.token, need, deadline) {
            Ok(Some(blocked)) => return Err(refusal(blocked.error(&target.subject))),
            Ok(None) => {}
            Err(error) => {
                let mut refused = refusal(error);
                if by_id && refused.code == tabref_core::contract::RefusalCode::CdpDocumentReplaced
                {
                    refused.code = tabref_core::contract::RefusalCode::StaleRef;
                }
                return Err(refused);
            }
        }

        let page = self.attach(tab, deadline).map_err(refusal)?;
        enable_downloads(self.connection, None, deadline).map_err(refusal)?;
        let watched = WatchedAction::start(self.connection, &page, deadline).map_err(refusal)?;
        self.connection
            .call(
                "Target.setDiscoverTargets",
                json!({ "discover": true }),
                None,
                deadline,
            )
            .map_err(refusal)?;
        self.capture_buffered_events();
        let cursor = self.event_cursor(tab);
        let started = Instant::now();
        let from = self.version;
        let input = self.dispatch(&target, action, deadline);
        let (mut legacy_readback, mut verified, mut error) = match input {
            Ok(readback) => (readback, true, None),
            Err(error)
                if matches!(
                    error.disposition,
                    DeliverySemantics::NotDelivered | DeliverySemantics::Unknown
                ) =>
            {
                return Err(refusal(error));
            }
            Err(error) => (None, false, Some(error)),
        };

        let mut report = LegacyReport {
            page: Default::default(),
            settle: Default::default(),
            readback: None,
            error: None,
        };
        match watched.finish(self.connection, deadline) {
            Ok((settle, page)) => {
                report.settle = settle;
                report.page = page.unwrap_or_default();
            }
            Err(failure) => {
                error.get_or_insert_with(|| after_delivery(failure));
            }
        }
        for dialog in &report.settle.dialogs {
            let owner = dialog["tab"]
                .as_str()
                .map_or_else(|| tab.clone(), str::to_owned);
            self.record_event(&owner, dialog_event(dialog));
        }
        self.capture_buffered_events();
        let mut events = self.action_events(tab, cursor);
        let opened = events
            .iter()
            .any(|event| matches!(event, Event::TabOpened { .. }));
        let mut navigated = report.settle.navigated;
        if !navigated && !opened && !watched.main_frame.is_empty() {
            match follow_late_navigation(
                self.connection,
                &page,
                &watched.main_frame,
                Duration::from_millis(60),
                deadline,
            ) {
                Ok(moved) => navigated = moved,
                Err(failure) => {
                    error.get_or_insert_with(|| after_delivery(failure));
                }
            }
        }
        if navigated || report.settle.same_document {
            let url = PageInfo::read(self.connection, tab, deadline)
                .map_or_else(|_| report.page.url.clone(), |info| info.url);
            self.record_event(
                tab,
                Event::Navigated {
                    url: redact_url(&url),
                },
            );
        }
        let before = self.downloads.clone();
        let _ = note_downloads(self.connection, &mut self.downloads, deadline);
        self.record_download_changes(tab, &before);
        events = self.action_events(tab, cursor);

        let readback = match &mut legacy_readback {
            Some(LegacyReadback::Fill(result)) => {
                verified &= result.verified;
                Some(Readback::Field {
                    value: result.observed.clone(),
                })
            }
            Some(LegacyReadback::Select(result)) => {
                verified &= read_element(self.connection, &target.page, &target.token, deadline)
                    .is_ok_and(|reading| reading.value.as_deref() == Some(result.value.as_str()));
                Some(Readback::Selected {
                    label: result.label.clone(),
                    value: result.value.clone(),
                })
            }
            _ => None,
        };
        let delivery = error
            .as_ref()
            .map_or(Delivery::Delivered { verified }, |error| {
                if error.disposition == DeliverySemantics::DeliveredUnverified
                    && error
                        .kind()
                        .is_none_or(|kind| !kind.starts_with("cdp_transport"))
                {
                    Delivery::Delivered { verified: false }
                } else {
                    uncertain(error)
                }
            });
        report.readback = legacy_readback;
        report.error = error;
        let coverage = Coverage {
            unread_frames: u32::try_from(report.page.unread_frames).unwrap_or(u32::MAX),
            unchecked_blocks: u32::try_from(report.page.unchecked_text_blocks).unwrap_or(u32::MAX),
        };
        Ok(ActionOutcome {
            target: target.id,
            delivery,
            settle: Settle {
                ms: millis(started.elapsed()),
                end: if deadline.is_expired() {
                    SettleEnd::Deadline
                } else {
                    SettleEnd::Quiet
                },
                near_empty: false,
            },
            changes: Since::Changes(ChangeSet {
                from,
                to: self.version,
                navigated,
                overflow: true,
                coverage,
                churn: Vec::new(),
                records: Vec::new(),
            }),
            events,
            readback,
            legacy: Some(report),
        })
    }

    fn dispatch(
        &mut self,
        target: &Resolved,
        action: Action,
        deadline: Deadline,
    ) -> Result<Option<LegacyReadback>, AppError> {
        let page = &target.page;
        let token = &target.token;
        match action {
            Action::Click { count } => {
                click_times(self.connection, page, token, u32::from(count), deadline)?;
                Ok(None)
            }
            Action::Fill { text } => fill(self.connection, page, token, &text, deadline)
                .map(|result| Some(LegacyReadback::Fill(result))),
            Action::Select { option } => {
                select_option(self.connection, page, token, &option, deadline)
                    .map(|result| Some(LegacyReadback::Select(result)))
            }
            _ => unreachable!(),
        }
    }

    fn action_events(&self, tab: &TabId, cursor: u64) -> Vec<Event> {
        self.events
            .get(tab)
            .map_or_else(Vec::new, |events| events.since(cursor).events)
    }
}

fn after_delivery(mut error: AppError) -> AppError {
    if matches!(
        error.disposition,
        DeliverySemantics::NotDelivered | DeliverySemantics::Unknown
    ) {
        error.disposition = DeliverySemantics::delivered_unverified();
    }
    let note = format!(
        "could not read what the action set off ({}); run tabref snap to see it",
        error.message
    );
    let mut details = error.details.take().unwrap_or_else(|| json!({}));
    if let Some(object) = details.as_object_mut() {
        let joined = object
            .get("report_error")
            .and_then(serde_json::Value::as_str)
            .map_or_else(|| note.clone(), |earlier| format!("{earlier}; {note}"));
        object.insert("report_error".into(), json!(joined));
    }
    error.details = Some(details);
    error.message = format!("the action was delivered, but {}", error.message);
    error.suggestion =
        Some("Do not repeat it; run tabref snap or tabref tabs to see where it led".into());
    error
}
