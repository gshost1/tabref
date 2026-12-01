use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::AppError;
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, ChangeSet, Coverage, Deadline, Delivery, Event, Readback,
    Refusal, Settle, SettleEnd, Since, TabId, Target, redact_url,
};

use super::LegacyEngine;
use super::action_dispatch::{checked_report, standalone_outcome};
use super::events::dialog_event;
use super::queries::millis;
use super::refusals::{
    after_delivery, delivery_after_input, id_error, input_result, refusal, target_kind,
};
use super::resolve::{Resolved, field_then_control};
use crate::press_key;
use crate::{
    ActionNeed, FocusTarget, FocusWatch, LocateIntent, PageInfo, WatchedAction, focus, focus_kept,
    focus_target, follow_late_navigation, note_downloads, read_element, release_focus_watch,
    wait_actionable, watch_focus,
};

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err, clippy::too_many_arguments)]
    pub(super) fn perform(
        &mut self,
        tab: &TabId,
        target: Target,
        action: Action,
        opts: ActOptions,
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
        let map_input_error = |error| if by_id { id_error(error) } else { error };
        let follow_late = opts.follow_late_navigation
            && matches!(
                action,
                Action::Click { count: 1 | 2 } | Action::Press { .. }
            );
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
            (Target::Locate(_), Action::Focus) => Some(
                field_then_control(|intent| self.resolve(tab, target.clone(), intent, deadline))
                    .map_err(refusal)?,
            ),
            _ => Some(
                self.resolve(tab, target, intent, deadline)
                    .map_err(refusal)?,
            ),
        };
        if let (Action::SetChecked(checked), Some(target)) = (&action, &target)
            && read_element(self.connection, &target.page, &target.token, deadline)
                .map_err(map_input_error)
                .map_err(refusal)?
                .checked
                == Some(*checked)
        {
            let mut outcome =
                standalone_outcome(target.id, self.version, Duration::ZERO, true, (None, None));
            if let Some(report) = &mut outcome.legacy {
                report.checked = Some(checked_report(*checked, true));
                report.known.clone_from(&target.known);
            }
            return Ok(outcome);
        }
        let chosen = self.prepare(target.as_ref(), &action, (need, by_id), deadline)?;

        let page = self.attach(tab, deadline).map_err(refusal)?;
        self.enable_action_downloads(deadline).map_err(refusal)?;
        let focus_background = if let (Some(_), Some(target)) = (&chosen, &target) {
            !crate::page_focused(self.connection, &target.page, deadline).map_err(refusal)?
        } else {
            false
        };
        let watched = WatchedAction::start(self.connection, &page, deadline).map_err(refusal)?;
        let mut report = LegacyReport {
            url_before: watched.mark.url.clone(),
            known: target
                .as_ref()
                .map_or_else(Vec::new, |target| target.known.clone()),
            focus_background,
            ..LegacyReport::default()
        };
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
            self.dispatch(target, action, &mut report, deadline)
        } else if let Action::Press { key, .. } = action {
            press_key(self.connection, &page, &key, deadline).map(|()| None)
        } else {
            unreachable!()
        };
        let (mut legacy_readback, mut verified, mut error) =
            match input_result(input.map_err(map_input_error)).map_err(refusal)? {
                Ok(readback) => (readback, true, None),
                Err(error) => (None, false, Some(error)),
            };
        let input_delivery = error.as_ref().map(delivery_after_input);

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
                report.page = page;
            }
            Err(failure) => {
                error.get_or_insert_with(|| after_delivery(failure));
            }
        }
        if let Some(LegacyReadback::Select(result)) = &legacy_readback {
            verified &= target.as_ref().is_some_and(|target| {
                read_element(self.connection, &target.page, &target.token, deadline)
                    .is_ok_and(|reading| reading.value.as_deref() == Some(result.value.as_str()))
            });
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
        if follow_late && !navigated && !opened && !watched.main_frame.is_empty() {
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
            let url = PageInfo::read(self.connection, tab, deadline).map_or_else(
                |_| {
                    report
                        .page
                        .as_ref()
                        .map_or(String::new(), |page| page.url.clone())
                },
                |info| info.url,
            );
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
            Some(LegacyReadback::Select(result)) => Some(Readback::Selected {
                label: result.label.clone(),
                value: result.value.clone(),
            }),
            Some(LegacyReadback::Focus { kept }) => {
                verified &= *kept;
                Some(Readback::Focus { focused: *kept })
            }
            _ => None,
        };
        let delivery = input_delivery.unwrap_or_else(|| {
            error
                .as_ref()
                .map_or(Delivery::Delivered { verified }, delivery_after_input)
        });
        report.readback = legacy_readback;
        report.error = error;
        let coverage = report
            .page
            .as_ref()
            .map_or_else(Coverage::default, |page| Coverage {
                unread_frames: u32::try_from(page.unread_frames).unwrap_or(u32::MAX),
                unchecked_blocks: u32::try_from(page.unchecked_text_blocks).unwrap_or(u32::MAX),
            });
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
            Err(error) => return Err(refusal(if by_id { id_error(error) } else { error })),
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
