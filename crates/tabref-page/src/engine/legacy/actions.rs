use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::contract::{
    Action, ActionOutcome, ChangeSet, Coverage, Deadline, Delivery, Event, NodeId, Readback,
    Refusal, Settle, SettleEnd, Since, TabId, Target, redact_url,
};
use tabref_core::{AppError, DeliverySemantics};

use super::LegacyEngine;
use super::action_dispatch::standalone_outcome;
use super::events::dialog_event;
use super::id::element_id;
use super::queries::millis;
use super::refusals::{after_delivery, refusal, target_kind, uncertain};
use crate::press_key;
use crate::{
    ActionNeed, ElementToken, FocusTarget, FocusWatch, LocateIntent, PageInfo, PageSession,
    WatchedAction, enable_downloads, focus, focus_kept, focus_target, follow_late_navigation,
    locate, note_downloads, read_element, release_focus_watch, snapshot_page_within_budget,
    wait_actionable, watch_focus,
};

pub(super) struct Resolved {
    pub(super) token: ElementToken,
    pub(super) page: PageSession,
    pub(super) id: NodeId,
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
            _ => return Err(target_kind()),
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
            Action::Type { .. } | Action::Append { .. } => (LocateIntent::Fill, ActionNeed::Fill),
            Action::Select { .. } => (LocateIntent::Select, ActionNeed::Select),
            Action::SetChecked(_) => (LocateIntent::Check, ActionNeed::Check),
            Action::Hover => (LocateIntent::Hover, ActionNeed::Hover),
            Action::Focus => (LocateIntent::Click, ActionNeed::Press),
            Action::Press { .. } => (LocateIntent::Click, ActionNeed::Press),
            Action::Scroll(scroll) => return self.scroll(tab, target, scroll, deadline),
            Action::Upload { files } => return self.upload(tab, target, files, deadline),
        };
        let by_id = matches!(target, Target::Id(_));
        let target = match (&target, &action) {
            (
                Target::Page,
                Action::Press {
                    in_target: false, ..
                },
            ) => None,
            (
                _,
                Action::Press {
                    in_target: false, ..
                },
            ) => return Err(refusal(target_kind())),
            _ => Some(
                self.resolve(tab, target, intent, deadline)
                    .map_err(refusal)?,
            ),
        };
        if let (Action::SetChecked(checked), Some(target)) = (&action, &target)
            && read_element(self.connection, &target.page, &target.token, deadline)
                .map_err(refusal)?
                .checked
                == Some(*checked)
        {
            return Ok(standalone_outcome(
                target.id,
                self.version,
                Duration::ZERO,
                true,
                (None, None),
            ));
        }
        let chosen = self.prepare(target.as_ref(), &action, (need, by_id), deadline)?;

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
        let mut focus_watch: Option<FocusWatch> = None;
        let input = if let (Some(chosen), Some(target)) = (&chosen, &target) {
            focus(self.connection, &target.page, chosen, deadline).and_then(|()| {
                focus_watch = Some(
                    watch_focus(
                        self.connection,
                        &target.page,
                        &chosen.token,
                        Duration::from_millis(300),
                        deadline,
                    )
                    .map_err(after_delivery)?,
                );
                Ok(None)
            })
        } else if let Some(target) = &target {
            self.dispatch(target, action, deadline)
        } else if let Action::Press { key, .. } = action {
            press_key(self.connection, &page, &key, deadline).map(|()| None)
        } else {
            unreachable!()
        };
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
        let settled = watched.finish(self.connection, deadline);
        if let (Some(chosen), Some(watch), Some(target)) = (&chosen, focus_watch, &target) {
            if settled.is_ok() {
                match focus_kept(
                    self.connection,
                    &target.page,
                    &chosen.token,
                    watch,
                    deadline,
                ) {
                    Ok(kept) => legacy_readback = Some(LegacyReadback::Focus { kept }),
                    Err(failure) => {
                        error.get_or_insert_with(|| after_delivery(failure));
                    }
                }
            } else {
                release_focus_watch(self.connection, &target.page, deadline);
            }
        }
        match settled {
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
            Some(LegacyReadback::Append(result)) => {
                verified &= result.verified;
                Some(Readback::Field {
                    value: Some(result.observed.clone()),
                })
            }
            Some(LegacyReadback::Select(result)) => {
                verified &= target.as_ref().is_some_and(|target| {
                    read_element(self.connection, &target.page, &target.token, deadline).is_ok_and(
                        |reading| reading.value.as_deref() == Some(result.value.as_str()),
                    )
                });
                Some(Readback::Selected {
                    label: result.label.clone(),
                    value: result.value.clone(),
                })
            }
            Some(LegacyReadback::Focus { kept }) => {
                verified &= *kept;
                Some(Readback::Focus { focused: *kept })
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
            target: target
                .as_ref()
                .map_or_else(|| super::id::hash(tab), |target| target.id),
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

    #[allow(clippy::result_large_err)]
    fn prepare(
        &mut self,
        target: Option<&Resolved>,
        action: &Action,
        (need, by_id): (ActionNeed, bool),
        deadline: Deadline,
    ) -> Result<Option<FocusTarget>, Refusal> {
        let Some(target) = target else {
            return Ok(None);
        };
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
        if matches!(action, Action::Press { .. }) {
            focus(
                self.connection,
                &target.page,
                &FocusTarget {
                    token: target.token.clone(),
                    in_page: false,
                },
                deadline,
            )
            .map_err(refusal)?;
        }
        if matches!(action, Action::Focus) {
            let chosen = focus_target(self.connection, &target.page, &target.token, deadline)
                .map_err(refusal)?;
            if chosen.token != target.token
                && let Some(blocked) = wait_actionable(
                    self.connection,
                    &target.page,
                    &chosen.token,
                    ActionNeed::Press,
                    deadline,
                )
                .map_err(refusal)?
            {
                return Err(refusal(blocked.error(&target.subject)));
            }
            Ok(Some(chosen))
        } else {
            Ok(None)
        }
    }

    fn action_events(&self, tab: &TabId, cursor: u64) -> Vec<Event> {
        self.events
            .get(tab)
            .map_or_else(Vec::new, |events| events.since(cursor).events)
    }
}
