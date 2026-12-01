use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::AppError;
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, ChangeSet, Coverage, Deadline, Delivery, Event, Readback,
    Refusal, Settle, SettleEnd, Since, TabId, Target,
};

use super::super::mirror::password::password_or_unreadable;
use super::super::shared::dispatch::dispatch;
use super::super::shared::outcomes::{
    checked_report, millis, standalone_error, standalone_outcome,
};
use super::super::shared::refusals::{
    after_delivery, delivery_after_input, input_error, refusal, target_kind, uncertain,
};
use super::LegacyEngine;
use super::refusal_details::ResolutionDetails;
use super::resolve::{Resolved, field_then_control};
use crate::press_key;
use crate::{
    ActionNeed, FocusTarget, FocusWatch, LocateIntent, WatchedAction, focus, focus_kept,
    focus_target, read_element, release_focus_watch, wait_actionable, watch_focus,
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
        details: &mut ResolutionDetails,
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
            Action::Scroll(scroll) => return self.scroll(tab, target, scroll, deadline, details),
            Action::Upload { files } => return self.upload(tab, target, files, deadline, details),
        };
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
                field_then_control(|intent| {
                    self.resolve(tab, target.clone(), intent, deadline, Some(details))
                })
                .map_err(refusal)?,
            ),
            _ => Some(
                self.resolve(tab, target, intent, deadline, Some(details))
                    .map_err(refusal)?,
            ),
        };
        if let (Action::SetChecked(checked), Some(target)) = (&action, &target)
            && read_element(self.connection, &target.page, &target.token, deadline)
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
        let preflight_started = Instant::now();
        let before = self.connection.input_sends();
        let prepared = (|| -> Result<_, Refusal> {
            let chosen = self.prepare(target.as_ref(), &action, need, deadline)?;
            let page = self.attach(tab, deadline).map_err(refusal)?;
            self.enable_action_downloads(deadline).map_err(refusal)?;
            let focus_background = if !self.launched_by_tabref
                && let (Some(_), Some(target)) = (&chosen, &target)
            {
                !crate::page_focused(self.connection, &target.page, deadline).map_err(refusal)?
            } else {
                false
            };
            let watched = (!self.mirror_action)
                .then(|| WatchedAction::start(self.connection, &page, deadline))
                .transpose()
                .map_err(refusal)?;
            self.connection
                .call(
                    "Target.setDiscoverTargets",
                    json!({ "discover": true }),
                    None,
                    deadline,
                )
                .map_err(refusal)?;
            Ok((chosen, page, focus_background, watched))
        })();
        let (chosen, page, focus_background, watched) = match prepared {
            Ok(prepared) => prepared,
            Err(mut failure) => {
                if self.connection.input_sends() != before
                    && let (Some(target), Some(error)) = (&target, failure.legacy.take())
                {
                    return standalone_error(
                        target.id,
                        self.version,
                        preflight_started,
                        error,
                        true,
                    );
                }
                return Err(failure);
            }
        };
        let mut report = LegacyReport {
            url_before: watched
                .as_ref()
                .map_or_else(String::new, |watched| watched.mark.url.clone()),
            known: target
                .as_ref()
                .map_or_else(Vec::new, |target| target.known.clone()),
            focus_background,
            ..LegacyReport::default()
        };
        self.discard_target_events();
        let cursor = self.event_cursor(tab);
        let started = Instant::now();
        let from = self.version;
        let mut focus_watch: Option<FocusWatch> = None;
        let mut focus_watch_failed = false;
        let protect_field = self.protect_password_readback
            && matches!(
                action,
                Action::Fill { .. } | Action::Type { .. } | Action::Append { .. }
            );
        let mut password = protect_field
            && target.as_ref().is_some_and(|target| {
                password_or_unreadable(self.connection, &target.page, &target.token, deadline)
            });
        if self.mirror_action {
            self.connection.poll_pending(deadline).map_err(refusal)?;
            self.mirror_dispatch =
                Some((Instant::now(), self.connection.take_observed_events(tab).0));
        }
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
                    .map_err(|error| {
                        focus_watch_failed = true;
                        after_delivery(error)
                    })?,
                );
                Ok(None)
            })
        } else if let Some(target) = &target {
            dispatch(
                self.connection,
                (&target.page, &target.token),
                action,
                (&mut report, self.mirror_action),
                deadline,
            )
        } else if let Action::Press { key, .. } = action {
            press_key(self.connection, &page, &key, deadline).map(|()| None)
        } else {
            unreachable!()
        };
        let mut navigated = false;
        let legacy_readback = match input {
            Err(error) => {
                report.error = Some(
                    input_error(error, self.connection.input_sends() != before).map_err(refusal)?,
                );
                None
            }
            Ok(mut readback) => {
                if protect_field && !password && readback.is_some() {
                    password = target.as_ref().is_some_and(|target| {
                        password_or_unreadable(
                            self.connection,
                            &target.page,
                            &target.token,
                            deadline,
                        )
                    });
                }
                let effects = match &watched {
                    Some(watched) => {
                        watched
                            .finish(self.connection, deadline)
                            .and_then(|(settle, page)| {
                                report.settle = settle;
                                report.page = page;
                                self.action_effects(watched, &mut report, follow_late, deadline)
                            })
                    }
                    None => {
                        self.capture_target_events(tab);
                        Ok(false)
                    }
                };
                match effects {
                    Ok(moved) => {
                        navigated = moved;
                        if let (Some(chosen), Some(watch), Some(target)) =
                            (&chosen, focus_watch, &target)
                        {
                            match focus_kept(
                                self.connection,
                                &target.page,
                                &chosen.token,
                                watch,
                                deadline,
                            ) {
                                Ok(kept) => readback = Some(LegacyReadback::Focus { kept }),
                                Err(error) => report.error = Some(after_delivery(error)),
                            }
                        }
                    }
                    Err(error) => {
                        if let (Some(_), Some(target)) = (focus_watch, &target) {
                            release_focus_watch(self.connection, &target.page, deadline);
                        }
                        report.error = Some(after_delivery(error));
                    }
                }
                readback
            }
        };
        let mut verified = true;
        let mut readback = match &legacy_readback {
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
            Some(LegacyReadback::Select(result)) if report.error.is_none() => {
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
        if password && let Some(Readback::Field { value: Some(value) }) = &mut readback {
            crate::mirror::password::mask(value);
        }
        let delivery = match &report.error {
            Some(error) if focus_watch_failed => uncertain(error),
            Some(error) => delivery_after_input(error),
            None => Delivery::Delivered { verified },
        };
        report.readback = legacy_readback;
        let coverage = report
            .page
            .as_ref()
            .map_or_else(Coverage::default, |page| Coverage {
                unread_frames: u32::try_from(page.unread_frames).unwrap_or(u32::MAX),
                unchecked_elements: u32::try_from(page.unchecked_text_blocks).unwrap_or(u32::MAX),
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
            events: self.action_events(tab, cursor),
            readback,
            legacy: Some(report),
        })
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn prepare(
        &mut self,
        target: Option<&Resolved>,
        action: &Action,
        need: ActionNeed,
        deadline: Deadline,
    ) -> Result<Option<FocusTarget>, Refusal> {
        let Some(target) = target else {
            return Ok(None);
        };
        match wait_actionable(self.connection, &target.page, &target.token, need, deadline) {
            Ok(Some(blocked)) => return Err(refusal(blocked.error(&target.subject))),
            Ok(None) => {}
            Err(error) => return Err(refusal(error)),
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
