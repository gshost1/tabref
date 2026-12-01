use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use tabref_core::{
    AppError, Deadline,
    contract::{Event, Settle, SettleEnd, TabId},
};

use crate::mirror::missing_context;
use crate::settle::{
    page_barrier::page_turn, settle_tracker::SettleTracker, settle_wait::SettleWait,
};

use super::super::shared::outcomes::millis;
use super::MirrorEngine;
use super::delivery::frame_detached;

const SAMPLE: Duration = Duration::from_millis(10);
const TURN_CAP: Duration = Duration::from_millis(100);
const LATE_NAVIGATION: Duration = Duration::from_millis(60);

pub(super) struct ActionSettlement {
    tracker: SettleTracker,
    loading_children: HashSet<String>,
    child_load_ended: bool,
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
                "Page.frameStoppedLoading" | "Page.frameDetached" => {
                    self.child_load_ended |= self.loading_children.remove(frame);
                }
                _ => {}
            }
        }
    }

    fn retry_child_sync(&self, error: &AppError, retrying: bool) -> bool {
        self.child_transition(retrying) && (missing_context(error) || frame_detached(error))
    }

    fn child_transition(&self, retrying: bool) -> bool {
        retrying || self.child_load_ended || !self.loading_children.is_empty()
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
            child_load_ended: false,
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
            self.collect_observations(tab);
            let child_transition = self
                .tabs
                .get(tab)
                .and_then(|state| state.settlement.as_ref())
                .is_some_and(|settlement| settlement.child_transition(false));
            if !self.keeps_delivery(&error, child_transition) {
                return Err(error);
            }
        }
        let mut dom_start = None;
        let mut late_until = None;
        let mut last_change = Instant::now();
        let mut version = self.tabs[tab].history.current().map(|model| model.version);
        let mut retrying_child_sync = false;
        loop {
            if let Some(settlement) = self
                .tabs
                .get_mut(tab)
                .and_then(|state| state.settlement.as_mut())
            {
                settlement.child_load_ended = false;
            }
            let sync = if limit.is_expired() {
                Ok(())
            } else {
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
            let child_transition = settlement.child_transition(retrying_child_sync);
            if sync
                .as_ref()
                .is_err_and(|error| !self.keeps_delivery(error, child_transition))
            {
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
            let retry = sync
                .as_ref()
                .is_err_and(|error| settlement.retry_child_sync(error, retrying_child_sync));
            if limit.is_expired() {
                if sync.is_err() || retrying_child_sync || state.process_dirty {
                    return Ok(SettleEnd::Capped);
                }
                return Ok(match wait {
                    SettleWait::Navigation | SettleWait::Network => SettleEnd::Capped,
                    SettleWait::QuietUntil(_) | SettleWait::Done => SettleEnd::Quiet,
                });
            }
            retrying_child_sync = retry;
            if retry {
                std::thread::sleep(limit.remaining().min(SAMPLE));
                continue;
            }
            sync?;
            if state.process_dirty {
                std::thread::sleep(limit.remaining().min(SAMPLE));
                continue;
            }
            if settlement.child_load_ended {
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
                SettleWait::Network | SettleWait::QuietUntil(_) => now >= network_end,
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
