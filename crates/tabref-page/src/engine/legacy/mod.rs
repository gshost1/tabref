mod action_dispatch;
mod actions;
mod events;
mod id;
mod model;
mod queries;
mod refusals;
mod scroll;
mod snapshot;
mod upload_css;
mod waiting;

use std::collections::HashMap;
use tabref_cdp::attach_to_target;
use tabref_core::AppError;
use tabref_core::contract::{
    Action, ActionOutcome, Deadline, ElementReading, Engine, EngineConfig, EventCursor, EventSlice,
    Hit, Json, Look, NodeId, OpenOutcome, Refusal, Screenshot, Since, TabId, TabInfo, Target,
    WaitFor, WaitOutcome,
};

use crate::{CdpConnection, ElementToken, PageSession};

pub use model::outline_of;
#[cfg(test)]
pub(crate) use model::{assert_fixture_round_trip, assert_outline_round_trip};

pub struct LegacyEngine<'a> {
    connection: &'a mut CdpConnection,
    config: EngineConfig,
    version: u64,
    sessions: HashMap<TabId, PageSession>,
    tokens: HashMap<TabId, HashMap<NodeId, ElementToken>>,
    events: HashMap<TabId, events::TabEvents>,
    downloads: Vec<crate::DownloadRecord>,
    reported_downloads: std::collections::HashSet<String>,
    current: Option<TabId>,
}

impl<'a> LegacyEngine<'a> {
    pub fn new(connection: &'a mut CdpConnection, config: EngineConfig) -> Self {
        Self {
            connection,
            config,
            version: 0,
            sessions: HashMap::new(),
            tokens: HashMap::new(),
            events: HashMap::new(),
            downloads: Vec::new(),
            reported_downloads: Default::default(),
            current: None,
        }
    }

    pub fn set_current_tab(&mut self, tab: TabId) {
        self.current = Some(tab);
    }

    fn attach(&mut self, target: &str, deadline: Deadline) -> Result<PageSession, AppError> {
        if let Some(page) = self.sessions.get(target)
            && !self.connection.is_session_detached(&page.session_id)
        {
            return Ok(page.clone());
        }
        let page = attach_to_target(self.connection, target, deadline)?;
        self.sessions.insert(target.to_owned(), page.clone());
        Ok(page)
    }

    fn element(
        &mut self,
        tab: &TabId,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<ElementToken, AppError> {
        if let Some(token) = self.tokens.get(tab).and_then(|tokens| tokens.get(&id)) {
            return Ok(token.clone());
        }
        self.read_model(tab, None, None, deadline)?;
        self.tokens
            .get(tab)
            .and_then(|tokens| tokens.get(&id))
            .cloned()
            .ok_or_else(stale_ref)
    }
}

fn stale_ref() -> AppError {
    AppError::stale_ref_because("that element is no longer in the page".to_owned())
}

fn default_deadline() -> Result<Deadline, AppError> {
    Deadline::after(5_000)
}

impl Engine for LegacyEngine<'_> {
    fn look(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError> {
        self.read_model(tab, root, since, deadline)
    }

    fn changes_since(&mut self, _tab: &TabId, _since: u64) -> Result<Since, AppError> {
        Ok(Since::Gone)
    }

    fn act(
        &mut self,
        tab: &TabId,
        target: Target,
        action: Action,
        deadline: Deadline,
    ) -> Result<ActionOutcome, Refusal> {
        self.perform(tab, target, action, deadline)
    }

    fn search(
        &mut self,
        tab: &TabId,
        text: &str,
        role: Option<&str>,
        deadline: Deadline,
    ) -> Result<Vec<Hit>, AppError> {
        self.search_page(tab, text, role, deadline)
    }

    fn read_element(
        &mut self,
        tab: &TabId,
        id: NodeId,
        deadline: Deadline,
    ) -> Result<ElementReading, AppError> {
        let token = self.element(tab, id, deadline)?;
        let page = self.attach(&token.target_id, deadline)?;
        crate::read_element(self.connection, &page, &token, deadline)
    }

    fn wait(
        &mut self,
        tab: &TabId,
        condition: WaitFor,
        deadline: Deadline,
    ) -> Result<WaitOutcome, AppError> {
        self.wait_on(tab, condition, deadline)
    }

    fn eval(&mut self, tab: &TabId, expr: &str, deadline: Deadline) -> Result<Json, AppError> {
        let page = self.attach(tab, deadline)?;
        crate::evaluate(self.connection, &page, expr, deadline)
    }

    fn screenshot(
        &mut self,
        tab: &TabId,
        root: Option<NodeId>,
        deadline: Deadline,
    ) -> Result<Screenshot, AppError> {
        let token = root.map(|id| self.element(tab, id, deadline)).transpose()?;
        let target = token
            .as_ref()
            .map_or(tab.as_str(), |token| &token.target_id);
        let page = self.attach(target, deadline)?;
        if let Some(token) = &token
            && let Some(blocked) = crate::wait_actionable(
                self.connection,
                &page,
                token,
                crate::ActionNeed::Shown,
                deadline,
            )?
        {
            return Err(blocked.error("that element"));
        }
        let screenshot =
            crate::capture_screenshot(self.connection, &page, token.as_ref(), deadline)?;
        Ok(Screenshot {
            png: screenshot.png,
            device_scale: screenshot.device_scale,
        })
    }

    fn tabs(&mut self) -> Result<Vec<TabInfo>, AppError> {
        self.list_tabs()
    }

    fn open(
        &mut self,
        url: &str,
        new_tab: bool,
        deadline: Deadline,
    ) -> Result<OpenOutcome, AppError> {
        self.open_page(url, new_tab, deadline)
    }

    fn close(&mut self, tab: &TabId) -> Result<(), AppError> {
        tabref_cdp::close_target(self.connection, tab, default_deadline()?)?;
        self.tokens.remove(tab);
        self.sessions.remove(tab);
        self.events.remove(tab);
        if self.current.as_ref() == Some(tab) {
            self.current = None;
        }
        Ok(())
    }

    fn events_since(&mut self, tab: &TabId, cursor: EventCursor) -> Result<EventSlice, AppError> {
        self.capture_buffered_events();
        Ok(self.events.get(tab).map_or(
            EventSlice {
                events: Vec::new(),
                cursor,
                lost: 0,
            },
            |events| events.since(cursor),
        ))
    }
}
