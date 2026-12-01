mod action_effects;
#[cfg(test)]
mod action_tests;
mod actions;
#[cfg(test)]
mod binding_tests;
#[cfg(test)]
mod delivery_tests;
pub(in crate::engine) mod events;
mod id;
mod model;
mod preflight;
mod queries;
pub(in crate::engine) mod refusal_details;
pub(super) mod resolve;
#[cfg(test)]
mod resolve_tests;
#[cfg(test)]
mod review_tests;
pub(in crate::engine) mod scroll;
mod search;
mod snapshot;
#[cfg(test)]
mod unsupported_target_tests;
mod upload;
mod waiting;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;
use tabref_cdp::attach_to_target;
use tabref_core::AppError;
use tabref_core::contract::{
    ActOptions, Action, ActionOutcome, Deadline, ElementReading, Engine, EngineConfig, EventCursor,
    EventSlice, Hit, Json, Look, NodeId, OpenOutcome, Refusal, Screenshot, Since, TabId, TabInfo,
    Target, WaitFor, WaitOutcome,
};

use crate::{CdpConnection, ElementToken, PageSession};

pub use id::control_id;
pub use model::outline_of;
#[cfg(test)]
pub(crate) use model::{assert_fixture_round_trip, assert_outline_round_trip};

type BoundRefs = HashMap<NodeId, (ElementToken, String, Option<String>)>;

pub struct LegacyEngine<'a> {
    connection: &'a mut CdpConnection,
    config: EngineConfig,
    version: u64,
    sessions: HashMap<TabId, PageSession>,
    pending_popup_loads: HashSet<TabId>,
    adopted_sessions: HashMap<TabId, PageSession>,
    bound_refs: HashMap<TabId, BoundRefs>,
    tokens: HashMap<TabId, HashMap<NodeId, ElementToken>>,
    identities: HashMap<TabId, HashMap<NodeId, (String, Option<String>)>>,
    non_elements: HashMap<TabId, HashSet<NodeId>>,
    events: HashMap<TabId, events::TabEvents>,
    downloads: Vec<crate::DownloadRecord>,
    download_folder: Option<PathBuf>,
    reported_downloads: std::collections::HashSet<String>,
    current: Option<TabId>,
    launched_by_tabref: bool,
    pub(in crate::engine) protect_password_readback: bool,
    pub(in crate::engine) acted_token: Option<ElementToken>,
    pub(in crate::engine) mirror_action: bool,
    pub(in crate::engine) mirror_dispatch: Option<(std::time::Instant, Vec<crate::CdpEvent>, u64)>,
}

impl<'a> LegacyEngine<'a> {
    fn begin_mirror_dispatch(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        if self.mirror_action {
            self.connection.poll_pending(deadline)?;
            let (events, dropped) = self.connection.take_observed_events(tab);
            self.mirror_dispatch = Some((std::time::Instant::now(), events, dropped));
        }
        Ok(())
    }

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
            pending_popup_loads: HashSet::new(),
            adopted_sessions: HashMap::new(),
            bound_refs: HashMap::new(),
            tokens: HashMap::new(),
            identities: HashMap::new(),
            non_elements: HashMap::new(),
            events: HashMap::new(),
            downloads: Vec::new(),
            download_folder,
            reported_downloads: Default::default(),
            current: None,
            launched_by_tabref: false,
            protect_password_readback: false,
            acted_token: None,
            mirror_action: false,
            mirror_dispatch: None,
        }
    }

    pub fn set_current_tab(&mut self, tab: TabId) {
        self.current = Some(tab);
    }

    pub fn set_launched_by_tabref(&mut self, launched: bool) {
        self.launched_by_tabref = launched;
    }

    pub(in crate::engine) fn refusal_tokens(
        &self,
        tab: &TabId,
        refusal: &Refusal,
    ) -> Vec<(NodeId, ElementToken)> {
        let target = refusal
            .details
            .pointer("/target/id")
            .and_then(serde_json::Value::as_u64);
        refusal
            .candidates
            .iter()
            .copied()
            .chain(target.map(NodeId))
            .filter_map(|id| {
                self.tokens
                    .get(tab)?
                    .get(&id)
                    .cloned()
                    .map(|token| (id, token))
            })
            .collect()
    }

    pub(in crate::engine) fn bind_mirror_token(
        &mut self,
        tab: &TabId,
        id: NodeId,
        page: PageSession,
        token: ElementToken,
    ) {
        self.sessions.insert(page.target_id.clone(), page);
        self.tokens
            .entry(tab.clone())
            .or_default()
            .insert(id, token);
    }

    /// Binds 0.2 snapshot refs, independently of the engine's own captures.
    pub fn bind_snapshot(
        &mut self,
        tab: &TabId,
        refs: Vec<(ElementToken, String, Option<String>)>,
    ) {
        self.bound_refs.insert(
            tab.clone(),
            refs.into_iter()
                .map(|entry| (control_id(&entry.0), entry))
                .collect(),
        );
    }

    /// Uses the surface's already-attached session for this target.
    pub fn adopt_session(&mut self, target: &str, page: PageSession) {
        self.adopted_sessions.insert(target.to_owned(), page);
    }
    fn known_tokens(&self, tab: &TabId) -> Vec<String> {
        let mut known: Vec<_> = if let Some(bound) = self.bound_refs.get(tab) {
            bound
                .values()
                .map(|(token, _, _)| token.to_string())
                .collect()
        } else {
            self.identities
                .get(tab)
                .into_iter()
                .flat_map(|items| items.keys())
                .filter_map(|id| self.tokens.get(tab)?.get(id).map(ToString::to_string))
                .collect()
        };
        known.sort_unstable();
        known.dedup();
        known
    }

    fn enable_action_downloads(&mut self, deadline: Deadline) -> Result<(), AppError> {
        match crate::enable_downloads(self.connection, self.download_folder.as_deref(), deadline) {
            Err(error) if error.kind() == Some("download_folder_unsafe") => Err(error),
            _ => Ok(()),
        }
    }

    fn attach(&mut self, target: &str, deadline: Deadline) -> Result<PageSession, AppError> {
        let page = if let Some(page) = self.adopted_sessions.get(target).or_else(|| {
            self.sessions
                .get(target)
                .filter(|page| !self.connection.is_session_detached(&page.session_id))
        }) {
            page.clone()
        } else {
            let page = attach_to_target(self.connection, target, deadline)?;
            self.sessions.insert(target.to_owned(), page.clone());
            page
        };
        if self.pending_popup_loads.remove(target) {
            let _ = tabref_cdp::wait_for_load(
                self.connection,
                &page,
                deadline.capped(Duration::from_secs(3)),
            );
        }
        Ok(page)
    }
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
        let root = root
            .map(|id| self.element(tab, id, crate::LocateIntent::Read, deadline))
            .transpose()?;
        self.read_model(tab, root.as_ref(), since, deadline)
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
        let mut details = refusal_details::ActionDetails::new(&target, &action);
        self.perform(tab, target, action, opts, deadline, &mut details.resolution)
            .map_err(|mut refusal| {
                refusal_details::set_intercepting_control(
                    &mut refusal,
                    details.resolution.token.as_ref(),
                    self.tokens.get(tab),
                );
                details.enrich(refusal)
            })
    }

    fn resolve(
        &mut self,
        tab: &TabId,
        target: &Target,
        action: Option<&Action>,
        deadline: Deadline,
    ) -> Result<NodeId, Refusal> {
        resolve::validate_request(if self.mirror_action { None } else { action }, deadline)?;
        let mut details = action.map_or_else(
            || refusal_details::ActionDetails::for_resolution(target),
            |action| refusal_details::ActionDetails::new(target, action),
        );
        if let Target::Block(label) = target
            && !matches!(action, Some(Action::Scroll(_)))
        {
            return self
                .resolve_block_id(tab, label, deadline)
                .map_err(|error| details.enrich(error));
        }
        self.resolve_address(
            tab,
            target,
            action,
            false,
            deadline,
            &mut details.resolution,
        )
        .map(|resolved| resolved.id())
        .map_err(|error| details.enrich(error))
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
            )?
        {
            return Err(blocked.error("{subject}"));
        }
        let screenshot =
            crate::capture_screenshot(self.connection, &page, token.as_ref(), deadline)?;
        Ok(Screenshot {
            png: screenshot.png,
            device_scale: screenshot.device_scale,
        })
    }

    fn tabs(&mut self, deadline: Deadline) -> Result<Vec<TabInfo>, AppError> {
        self.list_tabs(deadline)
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
        self.pending_popup_loads.remove(tab);
        self.tokens.remove(tab);
        self.identities.remove(tab);
        self.non_elements.remove(tab);
        self.sessions.remove(tab);
        self.adopted_sessions.remove(tab);
        self.bound_refs.remove(tab);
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
