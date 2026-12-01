use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use serde_json::json;
use tabref_cdp::{CdpConnection, CdpEvent, PageSession, attach_to_target};
use tabref_core::contract::TabId;
use tabref_core::{AppError, Deadline};

use crate::mirror::{Mirror, MirrorEvent};

const OBSERVATION_CAP: usize = 8_192;
const OBSERVED_METHODS: &[&str] = &[
    "Runtime.consoleAPICalled",
    "Runtime.exceptionThrown",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFinished",
    "Network.loadingFailed",
    "Network.dataReceived",
    "Page.frameRequestedNavigation",
    "Page.frameScheduledNavigation",
    "Page.frameStartedLoading",
    "Page.frameStartedNavigating",
    "Page.frameNavigated",
    "Page.navigatedWithinDocument",
    "Page.domContentEventFired",
    "Page.frameStoppedLoading",
    "Page.javascriptDialogOpening",
    "Page.frameAttached",
    "Page.frameDetached",
    "Target.targetCreated",
    "Browser.downloadWillBegin",
    "Browser.downloadProgress",
];

pub struct MirrorConnection {
    connection: CdpConnection,
    tabs: BTreeMap<TabId, HeldTab>,
    discovering: bool,
}

struct HeldTab {
    page: PageSession,
    observer: Mirror,
    network_sessions: HashSet<String>,
    pending: VecDeque<MirrorEvent>,
}

impl MirrorConnection {
    pub fn new(connection: CdpConnection) -> Self {
        Self {
            connection,
            tabs: BTreeMap::new(),
            discovering: false,
        }
    }

    pub fn connection(&mut self) -> &mut CdpConnection {
        &mut self.connection
    }

    pub(super) fn observations(&mut self, tab: &TabId) -> (Vec<CdpEvent>, u64) {
        self.connection.take_observed_events(tab)
    }

    pub(super) fn is_closed(&self) -> bool {
        self.connection.is_closed()
    }

    pub fn hold(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        if self.tabs.contains_key(tab) {
            return Ok(());
        }
        let connection = &mut self.connection;
        let page = attach_to_target(connection, tab, deadline)?;
        connection.observe_events(
            tab,
            HashSet::from([page.session_id.clone()]),
            OBSERVED_METHODS,
            OBSERVATION_CAP,
        );
        connection.observe_browser_events(tab);
        if !self.discovering {
            if let Err(error) = connection.call(
                "Target.setDiscoverTargets",
                json!({"discover": true}),
                None,
                deadline,
            ) {
                connection.remove_event_observer(tab);
                detach(connection, &page, deadline);
                return Err(error);
            }
            self.discovering = true;
        }
        let observer = match Mirror::install(connection, &page, deadline) {
            Ok(observer) => observer,
            Err(error) => {
                connection.remove_event_observer(tab);
                detach(connection, &page, Deadline::after(250).unwrap_or(deadline));
                return Err(error);
            }
        };
        self.tabs.insert(
            tab.clone(),
            HeldTab {
                page,
                observer,
                network_sessions: HashSet::new(),
                pending: VecDeque::new(),
            },
        );
        if let Err(error) = self.pump_tab(tab, deadline) {
            self.release(tab, Deadline::after(250).unwrap_or(deadline));
            return Err(error);
        }
        Ok(())
    }

    pub fn pump_tab(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        let held = self
            .tabs
            .get_mut(tab)
            .ok_or_else(|| AppError::stale_ref(tab))?;
        let connection = &mut self.connection;
        held.pending
            .extend(held.observer.pump(connection, deadline)?);
        let sessions: HashSet<_> = held
            .observer
            .frames()
            .map(|frame| frame.session_id.as_str())
            .chain([held.page.session_id.as_str()])
            .collect();
        connection.observe_events(
            tab,
            sessions
                .iter()
                .map(|session| (*session).to_owned())
                .collect(),
            OBSERVED_METHODS,
            OBSERVATION_CAP,
        );
        held.network_sessions
            .retain(|session| sessions.contains(session.as_str()));
        for session in sessions {
            if !held.network_sessions.contains(session) {
                connection.call("Network.enable", json!({}), Some(session), deadline)?;
                held.network_sessions.insert(session.to_owned());
            }
        }
        Ok(())
    }

    /// Returns events to the model consumer without holding them in a second,
    /// unbounded idle queue.
    pub fn tick(&mut self, deadline: Deadline) -> HashMap<TabId, Vec<MirrorEvent>> {
        let mut batches = HashMap::new();
        let tabs: Vec<_> = self.tabs.keys().cloned().collect();
        for tab in tabs {
            let _ = self.pump_tab(&tab, deadline);
            if let Some(held) = self.tabs.get_mut(&tab) {
                let mut events: Vec<_> = held.pending.drain(..).collect();
                if self.connection.is_session_detached(&held.page.session_id) {
                    events.push(MirrorEvent {
                        session_id: held.page.session_id.clone(),
                        frame_id: tab.clone(),
                        kind: crate::mirror::MirrorEventKind::FrameGone,
                    });
                    self.release(&tab, deadline);
                }
                if !events.is_empty() {
                    batches.insert(tab, events);
                }
            }
        }
        batches
    }

    pub fn with_tab<T>(
        &mut self,
        tab: &TabId,
        operation: impl FnOnce(
            &mut CdpConnection,
            &PageSession,
            &mut Mirror,
            &mut VecDeque<MirrorEvent>,
        ) -> T,
    ) -> Option<T> {
        let held = self.tabs.get_mut(tab)?;
        Some(operation(
            &mut self.connection,
            &held.page,
            &mut held.observer,
            &mut held.pending,
        ))
    }

    pub fn release(&mut self, tab: &TabId, deadline: Deadline) {
        if let Some(held) = self.tabs.remove(tab) {
            let connection = &mut self.connection;
            connection.remove_event_observer(tab);
            let _ = held.observer.uninstall(connection, deadline);
            detach(connection, &held.page, deadline);
        }
    }

    pub fn shutdown(mut self, deadline: Deadline) {
        while let Some((tab, _)) = self.tabs.first_key_value() {
            self.release(&tab.clone(), deadline);
        }
    }
}

fn detach(connection: &mut CdpConnection, page: &PageSession, deadline: Deadline) {
    let _ = connection.call(
        "Target.detachFromTarget",
        json!({"sessionId": page.session_id}),
        None,
        deadline,
    );
}
