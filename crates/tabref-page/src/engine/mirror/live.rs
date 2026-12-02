use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use tabref_cdp::CdpConnection;
use tabref_core::{
    AppError, Deadline,
    contract::{EngineConfig, Item, Look, NodeId, TabId},
};

use crate::mirror::{Facts, FrameWorld, Mirror, MirrorEvent, NodeId as DomId, missing_context};

use super::{
    MirrorConnection, MirrorModelStore, ModelHistory, ax::AxCache, delivery::with_failed_frame,
    project::Projection, replay::FrameDom,
};

pub struct MirrorEngine {
    pub(super) connection: MirrorConnection,
    pub(super) config: EngineConfig,
    pub(super) tabs: HashMap<TabId, Tab>,
    pub(super) ids: MirrorModelStore,
    pub(super) current: Option<TabId>,
    pub(super) recording: super::recording::Recording,
    pub(super) download_folder: Option<PathBuf>,
}

pub(super) struct Tab {
    pub frames: BTreeMap<String, Frame>,
    pub(super) modal_open: bool,
    pub history: ModelHistory,
    pub(super) roots: Option<(NodeId, NodeId)>,
    pub(super) document: String,
    pub(super) events: VecDeque<MirrorEvent>,
    pub(super) refresh: Option<(String, super::processing::Refresh)>,
    pub(super) publish_pending: Option<u32>,
    pub(super) process_dirty: bool,
    pub(super) visibility_unchecked: u32,
    pub(super) event_log: super::events::EventLog,
    pub(super) settlement: Option<super::settlement::ActionSettlement>,
    pub(super) seed_failures: HashMap<String, (FrameWorld, u8)>,
}

pub(super) struct Frame {
    pub world: FrameWorld,
    pub dom: FrameDom,
    pub ax: AxCache,
    pub projection: Projection,
    pub(super) facts: HashMap<DomId, Facts>,
    pub(super) rows: HashMap<DomId, u32>,
    pub(super) owner: Option<(String, DomId)>,
    pub(super) shadow_gap: bool,
    pub(super) environment: Option<super::processing::Environment>,
}

impl MirrorEngine {
    pub fn new(connection: CdpConnection, config: EngineConfig) -> Self {
        Self {
            connection: MirrorConnection::new(connection),
            ids: MirrorModelStore::new(config.history_versions),
            config,
            tabs: HashMap::new(),
            current: None,
            recording: super::recording::Recording::from_env(),
            download_folder: None,
        }
    }

    pub fn connection(&mut self) -> &mut CdpConnection {
        self.connection.connection()
    }

    pub fn is_alive(&self) -> bool {
        !self.connection.is_closed()
    }

    pub fn set_current_tab(&mut self, tab: Option<TabId>) {
        self.current = tab;
    }

    pub fn set_download_folder(&mut self, folder: Option<PathBuf>) {
        self.download_folder = folder;
    }

    pub fn hold(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        self.connection.hold(tab, deadline)?;
        self.tabs.entry(tab.clone()).or_insert_with(|| Tab {
            frames: BTreeMap::new(),
            modal_open: false,
            history: ModelHistory::new(self.config.clone()),
            roots: None,
            document: String::new(),
            events: VecDeque::new(),
            refresh: None,
            publish_pending: None,
            process_dirty: false,
            visibility_unchecked: 0,
            event_log: Default::default(),
            settlement: None,
            seed_failures: HashMap::new(),
        });
        Ok(())
    }

    pub fn tick(&mut self, deadline: Deadline) {
        let mut incoming = self.connection.tick(deadline);
        for tab in self.tabs.keys().cloned().collect::<Vec<_>>() {
            if self.connection.with_tab(&tab, |_, _, _, _| ()).is_none() {
                self.tabs.remove(&tab);
                self.ids.forget_tab(&tab);
            } else {
                self.collect_observations(&tab);
                let _ = self.process(&tab, incoming.remove(&tab).unwrap_or_default(), deadline);
            }
        }
    }

    pub fn shutdown(self, deadline: Deadline) {
        self.connection.shutdown(deadline);
    }

    pub(super) fn sync(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        self.sync_coverage(tab, deadline, false)
    }

    pub(super) fn sync_look(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        self.sync_coverage(tab, deadline, true)
    }

    fn sync_coverage(
        &mut self,
        tab: &TabId,
        deadline: Deadline,
        look: bool,
    ) -> Result<(), AppError> {
        let result = self.sync_coverage_inner(tab, deadline, look);
        if result.is_err()
            && let Some(state) = self.tabs.get_mut(tab)
        {
            state.process_dirty = true;
        }
        result
    }

    fn sync_coverage_inner(
        &mut self,
        tab: &TabId,
        deadline: Deadline,
        look: bool,
    ) -> Result<(), AppError> {
        self.hold(tab, deadline)?;
        self.collect_observations(tab);
        if self.connection.with_tab(tab, |conn, page, _, _| {
            conn.is_session_detached(&page.session_id)
        }) == Some(true)
        {
            return Err(tabref_cdp::target_gone(
                "mirror sync",
                "page session detached",
            ));
        }
        self.connection.pump_tab(tab, deadline)?;
        let state = self
            .tabs
            .get_mut(tab)
            .ok_or_else(|| AppError::stale_ref(tab))?;
        let (events, refresh) = self
            .connection
            .with_tab(tab, |conn, _, mirror, pending| {
                let frames: Vec<_> = mirror
                    .frames()
                    .map(|world| world.frame_id.clone())
                    .collect();
                state.visibility_unchecked = 0;
                let mut refresh = !look
                    || state.frames.len() != frames.len()
                    || mirror.frames().any(|world| state.needs_seed(world));
                for frame in frames {
                    let coverage = if look {
                        mirror.look_coverage(conn, &frame, deadline)
                    } else {
                        mirror
                            .flush_coverage(conn, &frame, deadline)
                            .map(|(seq, skipped)| (seq, skipped, true))
                    };
                    match coverage {
                        Ok((_, skipped, flushed)) => {
                            refresh |= flushed;
                            state.visibility_unchecked =
                                state.visibility_unchecked.saturating_add(skipped);
                        }
                        Err(error) if missing_context(&error) => refresh = true,
                        Err(error) => return Err(with_failed_frame(error, &frame)),
                    }
                }
                pending.extend(mirror.pump(conn, deadline)?);
                Ok::<_, AppError>((pending.drain(..).collect::<Vec<_>>(), refresh))
            })
            .ok_or_else(|| AppError::stale_ref(tab))??;
        state
            .history
            .set_unchecked_visibility(state.visibility_unchecked);
        let result = if refresh
            || state.process_dirty
            || state.frames.values().any(|frame| !frame.rows.is_empty())
            || !events.is_empty()
            || !state.events.is_empty()
            || state.refresh.is_some()
            || state.publish_pending.is_some()
            || state.history.current().is_none()
        {
            self.process(tab, events, deadline)
        } else {
            Ok(())
        };
        self.collect_observations(tab);
        result
    }

    pub(super) fn collect_observations(&mut self, tab: &TabId) {
        if let Some(state) = self.tabs.get_mut(tab) {
            let (events, dropped) = self.connection.observations(tab);
            state.event_log.observation_drops(dropped);
            for event in events {
                if let Some(tracker) = &mut state.settlement {
                    tracker.absorb(tab, &event, std::time::Instant::now());
                }
                state.event_log.absorb(tab, event, &self.config);
            }
            state.event_log.retain_sessions(|session| {
                !self.connection.connection().is_session_detached(session)
            });
        }
    }

    /// The cache holds only the full-page model; scoped looks edit a private copy.
    pub(super) fn model_look(
        &self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
    ) -> Result<Look, AppError> {
        let state = self.tabs.get(tab).ok_or_else(|| AppError::stale_ref(tab))?;
        let mut model = state
            .history
            .cached_model()
            .ok_or_else(|| AppError::internal("Mirror has no readable document"))?;
        if let Some(root) = root {
            super::scope::scope(Arc::make_mut(&mut model), root)?;
        }
        Ok(Look {
            model: Arc::unwrap_or_clone(model),
            since: since.map(|from| state.history.changes_since(from)),
        })
    }
}

pub(super) fn read_facts(
    conn: &mut CdpConnection,
    mirror: &Mirror,
    world: &FrameWorld,
    ids: impl Iterator<Item = DomId>,
    deadline: Deadline,
) -> Result<HashMap<DomId, Facts>, AppError> {
    let ids: Vec<_> = ids.collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(mirror
        .facts(conn, &world.frame_id, &ids, deadline)
        .map_err(|error| with_failed_frame(error, &world.frame_id))?
        .into_iter()
        .map(|facts| (facts.id, facts))
        .collect())
}

pub(super) type FrameMounts = HashMap<NodeId, (String, Option<String>)>;

pub(super) fn graft(
    items: &mut Vec<Item>,
    dialogs: &mut Vec<Item>,
    (mounts, excluded): (&FrameMounts, &HashSet<NodeId>),
    fragments: &mut BTreeMap<String, super::project::Fragment>,
    shown: &mut usize,
) {
    items.retain(|item| !excluded.contains(&item.id()));
    for item in items {
        if let Item::Block(block) = item {
            if let Some((frame, label)) = mounts.get(&block.id)
                && let Some(child) = fragments.remove(frame)
            {
                block.label.clone_from(label);
                block.items = child.items;
                dialogs.extend(child.dialogs);
                *shown += 1;
            }
            graft(
                &mut block.items,
                dialogs,
                (mounts, excluded),
                fragments,
                shown,
            );
        }
    }
}

pub(super) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
