mod action_dispatch;
mod action_effects;
#[cfg(test)]
mod action_tests;
mod actions;
mod events;
mod id;
mod model;
mod queries;
mod refusals;
mod resolve;
#[cfg(test)]
mod review_tests;
mod scroll;
mod snapshot;
mod upload_css;
mod waiting;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use tabref_cdp::attach_to_target;
use tabref_core::AppError;
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, Deadline, ElementReading, Engine, EngineConfig, EventCursor,
    EventSlice, Hit, Json, Look, NodeId, OpenOutcome, Refusal, Screenshot, Since, TabId, TabInfo,
    Target, WaitFor, WaitOutcome,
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
    identities: HashMap<TabId, HashMap<NodeId, (String, Option<String>)>>,
    non_elements: HashMap<TabId, HashSet<NodeId>>,
    events: HashMap<TabId, events::TabEvents>,
    downloads: Vec<crate::DownloadRecord>,
    download_folder: Option<PathBuf>,
    reported_downloads: std::collections::HashSet<String>,
    current: Option<TabId>,
    launched_by_tabref: bool,
}

impl<'a> LegacyEngine<'a> {
    pub fn new(
        connection: &'a mut CdpConnection,
        config: EngineConfig,
        download_folder: Option<PathBuf>,
    ) -> Self {
        Self {
            connection,
            config,
            version: 0,
            sessions: HashMap::new(),
            tokens: HashMap::new(),
            identities: HashMap::new(),
            non_elements: HashMap::new(),
            events: HashMap::new(),
            downloads: Vec::new(),
            download_folder,
            reported_downloads: Default::default(),
            current: None,
            launched_by_tabref: false,
        }
    }

    pub fn set_current_tab(&mut self, tab: TabId) {
        self.current = Some(tab);
    }

    pub fn set_launched_by_tabref(&mut self, launched: bool) {
        self.launched_by_tabref = launched;
    }

    fn known_tokens(&self, tab: &TabId) -> Vec<String> {
        let mut known: Vec<_> = self
            .identities
            .get(tab)
            .into_iter()
            .flat_map(|items| items.keys())
            .filter_map(|id| self.tokens.get(tab)?.get(id).map(ToString::to_string))
            .collect();
        known.sort_unstable();
        known.dedup();
        known
    }

    fn enable_action_downloads(&mut self, deadline: Deadline) -> Result<(), AppError> {
        let Some(folder) = self.download_folder.as_deref() else {
            return Ok(());
        };
        match crate::enable_downloads(self.connection, Some(folder), deadline) {
            Err(error) if error.kind() == Some("download_folder_unsafe") => Err(error),
            _ => Ok(()),
        }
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
        intent: crate::LocateIntent,
        deadline: Deadline,
    ) -> Result<ElementToken, AppError> {
        if !self
            .tokens
            .get(tab)
            .is_some_and(|tokens| tokens.contains_key(&id))
            && !self
                .non_elements
                .get(tab)
                .is_some_and(|ids| ids.contains(&id))
        {
            self.read_model(tab, None, None, deadline)?;
        }
        if self
            .non_elements
            .get(tab)
            .is_some_and(|ids| ids.contains(&id))
        {
            return Err(refusals::target_kind());
        }
        let token = self
            .tokens
            .get(tab)
            .and_then(|tokens| tokens.get(&id))
            .cloned()
            .ok_or_else(|| missing_node(id))?;
        let page = self.attach(&token.target_id, deadline)?;
        if let Some((role, name)) = self.identities.get(tab).and_then(|items| items.get(&id)) {
            let mut live = crate::read_node_identity(self.connection, &page, &token, deadline)
                .map_err(refusals::id_error)?;
            if intent != crate::LocateIntent::Read
                && (&live.role != role || live.identity_name() != name.as_deref())
                && tabref_core::state::has_state(
                    &live.presentation.states,
                    tabref_core::state::HIDDEN,
                )
            {
                if let Some(blocked) = crate::wait_actionable(
                    self.connection,
                    &page,
                    &token,
                    crate::ActionNeed::Shown,
                    deadline,
                )
                .map_err(refusals::id_error)?
                {
                    return Err(blocked.error("{subject}"));
                }
                live = crate::read_node_identity(self.connection, &page, &token, deadline)
                    .map_err(refusals::id_error)?;
            }
            if &live.role != role || live.identity_name() != name.as_deref() {
                return Err(
                    AppError::stale_ref_because("{ref} changed since its snapshot").with_details(
                        serde_json::json!({
                            "kind": "cdp_node_drift",
                            "captured": {"role": role, "name": name},
                            "live": {"role": live.role, "name": live.identity_name()},
                        }),
                    ),
                );
            }
        } else {
            crate::act::remote_element::prove_document(self.connection, &page, &token, deadline)
                .map_err(refusals::id_error)?;
        }
        Ok(token)
    }
}

fn missing_node(id: NodeId) -> AppError {
    AppError::stale_ref_because("The node no longer exists in the page")
        .with_details(serde_json::json!({"kind": "cdp_node_gone", "node_id": id}))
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
        opts: ActOptions,
        deadline: Deadline,
    ) -> Result<ActionOutcome, Refusal> {
        self.perform(tab, target, action, opts, deadline)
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
        let token = self.element(tab, id, crate::LocateIntent::Read, deadline)?;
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
        let token = root
            .map(|id| self.element(tab, id, crate::LocateIntent::Read, deadline))
            .transpose()?;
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
            )
            .map_err(refusals::id_error)?
        {
            return Err(blocked.error("{subject}"));
        }
        let screenshot =
            crate::capture_screenshot(self.connection, &page, token.as_ref(), deadline).map_err(
                |error| {
                    if root.is_some() {
                        refusals::id_error(error)
                    } else {
                        error
                    }
                },
            )?;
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
        self.identities.remove(tab);
        self.non_elements.remove(tab);
        self.sessions.remove(tab);
        self.events.remove(tab);
        if self.current.as_ref() == Some(tab) {
            self.current = None;
        }
        Ok(())
    }

    fn events_since(&mut self, tab: &TabId, cursor: EventCursor) -> Result<EventSlice, AppError> {
        self.capture_target_events(tab);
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
