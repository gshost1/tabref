use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use tabref_cdp::is_timeout;
use tabref_core::{
    AppError, Deadline,
    contract::{Event, Settle, SettleEnd, TabId},
};

use crate::mirror::{missing_context, navigated_or_closed};
use crate::settle::{
    page_barrier::page_turn, settle_tracker::SettleTracker, settle_wait::SettleWait,
};

use super::super::shared::outcomes::millis;
use super::MirrorEngine;
use super::delivery::{frame_detached, frame_id, read_can_keep_delivery};

const SAMPLE: Duration = Duration::from_millis(10);
const TURN_CAP: Duration = Duration::from_millis(100);
const LATE_NAVIGATION: Duration = Duration::from_millis(60);

pub(super) struct ActionSettlement {
    tracker: SettleTracker,
    loading_children: HashSet<String>,
    ended_children: HashSet<String>,
}

impl ActionSettlement {
    pub(super) fn absorb(&mut self, tab: &str, event: &crate::CdpEvent, now: Instant) {
        self.tracker.absorb(event, now);
        if let Some(frame) = event.params["frameId"]
            .as_str()
            .filter(|frame| *frame != tab)
        {
            match event.method.as_str() {
                "Page.frameStartedLoading" => {
                    self.loading_children.insert(frame.to_owned());
                }
                "Page.frameStoppedLoading" | "Page.frameDetached"
                    if self.loading_children.remove(frame) =>
                {
                    self.ended_children.insert(frame.to_owned());
                }
                _ => {}
            }
        }
    }

    /// Some CDP reads return no frame ID; only those use the tab-wide transition.
    fn child_transition(&self, error: &AppError, retrying: Option<&AppError>) -> bool {
        if let Some(frame) = frame_id(error) {
            self.loading_children.contains(frame)
                || self.ended_children.contains(frame)
                || retrying.and_then(frame_id) == Some(frame)
        } else {
            retrying.is_some()
                || !self.ended_children.is_empty()
                || !self.loading_children.is_empty()
        }
    }
}

impl MirrorEngine {
    pub(super) fn wait_for_action_popup(&mut self, events: &[Event], deadline: Deadline) {
        if let Some(popup) = events.iter().rev().find_map(|event| match event {
            Event::TabOpened { tab, .. } => Some(tab),
            _ => None,
        }) && self.hold(popup, deadline).is_ok()
        {
            let _ = self.connection.with_tab(popup, |conn, page, _, _| {
                tabref_cdp::wait_for_load(conn, page, deadline.capped(Duration::from_secs(3)))
            });
        }
    }

    pub(super) fn settle_action(
        &mut self,
        tab: &TabId,
        start: Instant,
        follow_late: bool,
        deadline: Deadline,
    ) -> Result<Settle, AppError> {
        self.tabs
            .get_mut(tab)
            .ok_or_else(|| AppError::stale_ref(tab))?
            .settlement = Some(ActionSettlement {
            tracker: SettleTracker::new(tab),
            loading_children: HashSet::new(),
            ended_children: HashSet::new(),
        });
        let end = self.run_settle(tab, start, follow_late, deadline);
        if let Some(state) = self.tabs.get_mut(tab) {
            state.settlement = None;
        }
        end.map(|end| Settle {
            ms: millis(start.elapsed()),
            end,
            near_empty: false,
        })
    }

    fn run_settle(
        &mut self,
        tab: &TabId,
        start: Instant,
        follow_late: bool,
        deadline: Deadline,
    ) -> Result<SettleEnd, AppError> {
        let config = &self.config.settle;
        let span = |ms: u32| Duration::from_millis(u64::from(ms));
        let hard = start + span(config.hard_cap_ms);
        let network_end = start + span(config.network_cap_ms);
        let limit = deadline.capped(hard.saturating_duration_since(Instant::now()));
        let (network_quiet, dom_quiet, dom_cap) = (
            span(config.network_quiet_ms),
            span(config.dom_quiet_ms),
            span(config.dom_cap_ms),
        );
        let turn = self
            .connection
            .with_tab(tab, |conn, page, _, _| {
                page_turn(conn, page, limit.capped(TURN_CAP))
            })
            .ok_or_else(|| AppError::stale_ref(tab))?;
        if let Err(error) = turn {
            if missing_context(&error)
                && let Some(settlement) = self
                    .tabs
                    .get_mut(tab)
                    .and_then(|state| state.settlement.as_mut())
            {
                settlement.tracker.expect_navigation();
            }
            self.collect_observations(tab);
            if is_timeout(&error) {
                self.probe_after_timeout(deadline)?;
            } else if !navigated_or_closed(&error)
                && !read_can_keep_delivery(&error, self.connection.is_closed(), false)
            {
                return Err(error);
            }
        }
        let mut dom_start = None;
        let mut late_until = None;
        let mut last_change = Instant::now();
        let mut version = self.tabs[tab].history.current().map(|model| model.version);
        let mut retrying_child_sync = None;
        let mut retrying_ambiguous = None;
        loop {
            if let Some(settlement) = self
                .tabs
                .get_mut(tab)
                .and_then(|state| state.settlement.as_mut())
            {
                settlement.ended_children.clear();
            }
            let sync = if limit.is_expired() {
                retrying_ambiguous.take().map_or(Ok(()), Err)
            } else {
                retrying_ambiguous = None;
                self.sync(tab, limit)
            };
            if sync.is_err() {
                self.collect_observations(tab);
            }
            let state = self.tabs.get(tab).ok_or_else(|| AppError::stale_ref(tab))?;
            let settlement = state
                .settlement
                .as_ref()
                .ok_or_else(|| AppError::internal("Missing action settlement tracker"))?;
            let tracker = &settlement.tracker;
            let child_transition = sync.as_ref().is_err_and(|error| {
                settlement.child_transition(error, retrying_child_sync.as_ref())
            });
            let ambiguous = sync.as_ref().is_err_and(navigated_or_closed);
            if sync.as_ref().is_err_and(|error| {
                is_timeout(error)
                    || !(ambiguous
                        || read_can_keep_delivery(
                            error,
                            self.connection.is_closed(),
                            child_transition,
                        ))
            }) {
                return sync.map(|()| SettleEnd::Capped);
            }
            if ambiguous && (deadline.is_expired() || limit.is_expired()) {
                return sync.map(|()| SettleEnd::Capped);
            }
            if deadline.is_expired() {
                return Ok(SettleEnd::Deadline);
            }
            let now = Instant::now();
            let wait = if settlement.loading_children.is_empty() {
                tracker.next_wait(now, network_quiet)
            } else {
                SettleWait::Navigation
            };
            if limit.is_expired() {
                if sync.is_err() || retrying_child_sync.is_some() || state.process_dirty {
                    return Ok(SettleEnd::Capped);
                }
                return Ok(match wait {
                    SettleWait::Navigation | SettleWait::Network => SettleEnd::Capped,
                    SettleWait::QuietUntil(_) | SettleWait::Done => SettleEnd::Quiet,
                });
            }
            if let Err(error) = &sync
                && child_transition
                && (missing_context(error) || frame_detached(error))
            {
                retrying_child_sync = sync.err();
                std::thread::sleep(limit.remaining().min(SAMPLE));
                continue;
            }
            retrying_child_sync = None;
            if ambiguous {
                retrying_ambiguous = sync.err();
                std::thread::sleep(limit.remaining().min(SAMPLE));
                continue;
            }
            sync?;
            if state.process_dirty {
                std::thread::sleep(limit.remaining().min(SAMPLE));
                continue;
            }
            if !settlement.ended_children.is_empty() {
                continue;
            }
            let current = state.history.current().map(|model| model.version);
            if current != version {
                version = current;
                last_change = now;
            }
            if wait != SettleWait::Navigation
                && !tracker.navigating()
                && !tracker.same_document()
                && !tracker.saw_network()
            {
                if !follow_late {
                    return Ok(SettleEnd::Quiet);
                }
                let until = *late_until.get_or_insert(now + LATE_NAVIGATION);
                if now >= until {
                    return Ok(SettleEnd::Quiet);
                }
                std::thread::sleep(limit.remaining().min(SAMPLE).min(until - now));
                continue;
            }
            let network_ready = match wait {
                SettleWait::Navigation => false,
                SettleWait::Done => true,
                SettleWait::Network => now >= network_end,
                SettleWait::QuietUntil(until) => now >= until || now >= network_end,
            };
            if network_ready {
                let dom_start = *dom_start.get_or_insert(now);
                if now.duration_since(last_change.max(dom_start)) >= dom_quiet {
                    return Ok(SettleEnd::Quiet);
                }
                if now.duration_since(dom_start) >= dom_cap {
                    return Ok(SettleEnd::Busy);
                }
            } else {
                dom_start = None;
            }
            std::thread::sleep(limit.remaining().min(SAMPLE));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::engine::mirror::delivery::with_failed_frame;

    #[test]
    fn untagged_frame_detach_without_a_child_transition_cannot_keep_delivery() {
        let settlement = ActionSettlement {
            tracker: SettleTracker::new("top"),
            loading_children: HashSet::new(),
            ended_children: HashSet::new(),
        };
        let error = AppError::internal("AX read failed")
            .with_details(json!({"kind": "cdp_protocol_error"}))
            .with_platform_detail("Frame is detached.");
        assert!(frame_id(&error).is_none());
        assert!(!read_can_keep_delivery(
            &error,
            false,
            settlement.child_transition(&error, None),
        ));
    }

    #[test]
    fn a_known_detached_frame_must_match_the_child_transition() {
        let mut settlement = ActionSettlement {
            tracker: SettleTracker::new("top"),
            loading_children: HashSet::from(["child".into()]),
            ended_children: HashSet::new(),
        };
        let error = AppError::internal("AX read failed")
            .with_details(json!({"kind": "cdp_protocol_error"}))
            .with_platform_detail("Frame is detached.");
        let child = with_failed_frame(error.clone(), "child");
        let top = with_failed_frame(error.clone(), "top");
        assert!(settlement.child_transition(&child, None));
        assert!(settlement.child_transition(&error, None));
        assert!(!settlement.child_transition(&top, None));
        assert!(!settlement.child_transition(&with_failed_frame(error, "sibling"), None));
        settlement.loading_children.clear();
        assert!(settlement.child_transition(&child, Some(&child)));
        assert!(!settlement.child_transition(&top, Some(&child)));
    }
}

#[cfg(test)]
#[path = "settlement_action_tests.rs"]
mod action_tests;
