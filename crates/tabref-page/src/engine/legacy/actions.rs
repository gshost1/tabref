use std::time::{Duration, Instant};

use serde_json::json;
use tabref_core::contract::legacy::{LegacyReadback, LegacyReport};
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, ChangeSet, Coverage, Deadline, Delivery, Event, Readback,
    Refusal, Settle, SettleEnd, Since, TabId, Target,
};

use super::LegacyEngine;
use super::action_dispatch::{checked_report, standalone_error, standalone_outcome};
use super::queries::millis;
use super::refusal_details::ResolutionDetails;
use super::refusals::{
    after_delivery, delivery_after_input, input_error, refusal, target_kind, uncertain,
};
use super::resolve::{Resolved, ResolvedTarget, validate_request};
use crate::press_key;
use crate::{
    ActionNeed, FocusTarget, FocusWatch, WatchedAction, focus, focus_kept, focus_target,
    read_element, release_focus_watch, wait_actionable, watch_focus,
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
        validate_request(Some(&action), deadline)?;
        if match (&target, &action) {
            (
                Target::Page,
                Action::Press {
                    in_target: false, ..
                }
                | Action::Scroll(_),
            )
            | (Target::Block(_), Action::Scroll(_))
            | (Target::Css(_), Action::Upload { .. }) => false,
            (Target::Page | Target::Block(_) | Target::Css(_), _)
            | (
                _,
                Action::Press {
                    in_target: false, ..
                },
            ) => true,
            _ => false,
        } {
            return Err(refusal(target_kind()));
        }
        let started = Instant::now();
        let resolved =
            self.resolve_address(tab, &target, Some(&action), true, deadline, details)?;
        match &action {
            Action::Scroll(scroll) => return self.scroll(resolved, scroll, deadline, started),
            Action::Upload { files } => {
                let ResolvedTarget::Element(element) = resolved else {
                    unreachable!()
                };
                return self.upload(
                    element,
                    matches!(target, Target::Css(_)),
                    files,
                    deadline,
                    started,
                );
            }
            _ => {}
        }
        let (already_checked, chosen) = self.action_preflight(&resolved, &action, deadline)?;
        let opts = ActOptions {
            follow_late_navigation: opts.follow_late_navigation
                && matches!(
                    action,
                    Action::Click { count: 1 | 2 } | Action::Press { .. }
                ),
            ..opts
        };
        let (target, resolved_page) = match resolved {
            ResolvedTarget::Page(_, page) => (None, Some(page)),
            ResolvedTarget::Element(element) => (Some(element), None),
        };
        if already_checked && let (Action::SetChecked(checked), Some(target)) = (&action, &target) {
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
            if let (Action::Press { .. }, Some(target)) = (&action, &target) {
                self.focus_for_press(target, deadline)?;
            }
            let page = match resolved_page {
                Some(page) => page,
                None => self.attach(tab, deadline).map_err(refusal)?,
            };
            let focus_background = if !self.launched_by_tabref
                && let (Some(_), Some(target)) = (&chosen, &target)
            {
                !crate::page_focused(self.connection, &target.page, deadline).map_err(refusal)?
            } else {
                false
            };
            self.enable_action_downloads(deadline).map_err(refusal)?;
            let watched =
                WatchedAction::start(self.connection, &page, deadline).map_err(refusal)?;
            self.connection
                .call(
                    "Target.setDiscoverTargets",
                    json!({ "discover": true }),
                    None,
                    deadline,
                )
                .map_err(refusal)?;
            Ok((page, focus_background, watched))
        })();
        let (page, focus_background, watched) = match prepared {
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
            url_before: watched.mark.url.clone(),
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
            self.dispatch(target, action, &mut report, deadline)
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
                let effects =
                    watched
                        .finish(self.connection, deadline)
                        .and_then(|(settle, page)| {
                            report.settle = settle;
                            report.page = page;
                            self.action_effects(&watched, &mut report, opts, deadline)
                        });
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
        let readback = match &legacy_readback {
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
    pub(super) fn action_preflight(
        &mut self,
        target: &ResolvedTarget,
        action: &Action,
        deadline: Deadline,
    ) -> Result<(bool, Option<FocusTarget>), Refusal> {
        let ResolvedTarget::Element(target) = target else {
            return Ok((false, None));
        };
        let need = match action {
            Action::Click { .. } => ActionNeed::Click,
            Action::Fill { .. } | Action::Type { .. } | Action::Append { .. } => ActionNeed::Fill,
            Action::Select { .. } => ActionNeed::Select,
            Action::SetChecked(checked) => {
                if read_element(self.connection, &target.page, &target.token, deadline)
                    .map_err(refusal)?
                    .checked
                    == Some(*checked)
                {
                    return Ok((true, None));
                }
                ActionNeed::Check
            }
            Action::Hover => ActionNeed::Hover,
            Action::Focus | Action::Press { .. } => ActionNeed::Press,
            Action::Scroll(_) | Action::Upload { .. } => return Ok((false, None)),
        };
        match wait_actionable(self.connection, &target.page, &target.token, need, deadline) {
            Ok(Some(blocked)) => return Err(refusal(blocked.error(&target.subject))),
            Ok(None) => {}
            Err(error) => return Err(refusal(error)),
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
            Ok((false, Some(chosen)))
        } else {
            Ok((false, None))
        }
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn focus_for_press(
        &mut self,
        target: &Resolved,
        deadline: Deadline,
    ) -> Result<(), Refusal> {
        focus(
            self.connection,
            &target.page,
            &FocusTarget {
                token: target.token.clone(),
                in_page: false,
            },
            deadline,
        )
        .map_err(refusal)
    }

    fn action_events(&self, tab: &TabId, cursor: u64) -> Vec<Event> {
        self.events
            .get(tab)
            .map_or_else(Vec::new, |events| events.since(cursor).events)
    }
}
