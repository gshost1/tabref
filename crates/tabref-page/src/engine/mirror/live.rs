use std::collections::{BTreeMap, HashMap};

use tabref_cdp::CdpConnection;
use tabref_core::{
    AppError, Deadline,
    contract::{EngineConfig, Item, Look, NodeId, TabId},
};

use crate::mirror::{Facts, FrameWorld, Mirror, MirrorEvent, MirrorEventKind, NodeId as DomId};

use super::{
    MirrorConnection, MirrorModelStore, ModelHistory,
    ax::AxCache,
    project::{Input, Projection},
    replay::{FrameDom, Impact},
};

pub struct MirrorEngine {
    pub(super) connection: MirrorConnection,
    pub(super) config: EngineConfig,
    pub(super) tabs: HashMap<TabId, Tab>,
    pub(super) ids: MirrorModelStore,
    pub(super) current: Option<TabId>,
    pub(super) recording: super::recording::Recording,
}

pub(super) struct Tab {
    pub frames: BTreeMap<String, Frame>,
    pub history: ModelHistory,
    pub(super) roots: Option<(NodeId, NodeId)>,
    pub(super) document: String,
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

    pub fn hold(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        self.connection.hold(tab, deadline)?;
        self.tabs.entry(tab.clone()).or_insert_with(|| Tab {
            frames: BTreeMap::new(),
            history: ModelHistory::new(self.config.clone()),
            roots: None,
            document: String::new(),
        });
        Ok(())
    }

    pub fn tick(&mut self, deadline: Deadline) {
        for (tab, events) in self.connection.tick(deadline) {
            if events.iter().any(|event| {
                event.frame_id == tab && matches!(event.kind, MirrorEventKind::FrameGone)
            }) && self.connection.with_tab(&tab, |_, _, _, _| ()).is_none()
            {
                self.tabs.remove(&tab);
                self.ids.forget_tab(&tab);
            } else if self.process(&tab, events, deadline).is_err() {
                self.reset_frames(&tab);
            }
        }
    }

    pub fn shutdown(self, deadline: Deadline) {
        self.connection.shutdown(deadline);
    }

    pub(super) fn sync(&mut self, tab: &TabId, deadline: Deadline) -> Result<(), AppError> {
        self.hold(tab, deadline)?;
        let events = self
            .connection
            .with_tab(tab, |conn, _, mirror, pending| {
                pending.extend(mirror.pump(conn, deadline)?);
                let frames: Vec<_> = mirror
                    .frames()
                    .map(|world| world.frame_id.clone())
                    .collect();
                for frame in frames {
                    mirror.flush(conn, &frame, deadline)?;
                }
                pending.extend(mirror.pump(conn, deadline)?);
                Ok::<_, AppError>(pending.drain(..).collect::<Vec<_>>())
            })
            .ok_or_else(|| AppError::stale_ref(tab))??;
        if let Err(error) = self.process(tab, events, deadline) {
            self.reset_frames(tab);
            return Err(error);
        }
        Ok(())
    }

    fn reset_frames(&mut self, tab: &TabId) {
        if let Some(state) = self.tabs.get_mut(tab) {
            for frame in state.frames.keys() {
                self.ids.forget_frame(tab, frame);
            }
            state.frames.clear();
            state.roots = None;
        }
    }

    fn process(
        &mut self,
        tab: &TabId,
        events: Vec<MirrorEvent>,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let Some(state) = self.tabs.get_mut(tab) else {
            return Ok(());
        };
        let ids = &mut self.ids;
        let recording = &self.recording;
        let budget = self.config.node_budget_per_frame;
        self.connection
            .with_tab(tab, |conn, page, mirror, _| {
                let mut published = false;
                for event in events {
                    let frame = event.frame_id;
                    let current = mirror
                        .frames()
                        .find(|world| world.frame_id == frame)
                        .cloned();
                    let uncovered = match event.kind {
                        MirrorEventKind::Hello(hello) if current.is_some() => {
                            if state
                                .frames
                                .get(&frame)
                                .is_none_or(|frame| frame.dom.doc != hello.doc)
                            {
                                state.seed(
                                    (conn, page, mirror),
                                    current,
                                    ids,
                                    (budget, deadline),
                                )?;
                            }
                            0
                        }
                        MirrorEventKind::Resync(resync) if current.is_some() => {
                            if state.frames.get(&frame).is_none_or(|frame| {
                                frame.dom.doc != resync.doc || frame.dom.seq < resync.seq
                            }) {
                                state.seed(
                                    (conn, page, mirror),
                                    current,
                                    ids,
                                    (budget, deadline),
                                )?;
                            }
                            0
                        }
                        MirrorEventKind::Batch(batch) => {
                            let Some(frame) = state.frames.get_mut(&frame) else {
                                continue;
                            };
                            let Some(impact) = frame.dom.replay(batch)? else {
                                continue;
                            };
                            frame.refresh(
                                (conn, mirror, deadline),
                                &impact,
                                ids,
                                &page.target_id,
                            )?;
                            impact.uncovered
                        }
                        MirrorEventKind::FrameGone if current.is_none() => {
                            state.frames.remove(&frame);
                            ids.forget_frame(tab, &frame);
                            0
                        }
                        MirrorEventKind::ShadowCoverage(_) => {
                            if let Some(frame) = state.frames.get_mut(&frame) {
                                frame.shadow_gap = true;
                            }
                            0
                        }
                        _ => continue,
                    };
                    state.refresh_rows(conn, mirror, deadline)?;
                    state.publish(tab, ids, recording, uncovered)?;
                    published = true;
                }
                let missing: Vec<_> = mirror
                    .frames()
                    .filter(|world| !state.frames.contains_key(&world.frame_id))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    for world in missing {
                        state.seed((conn, page, mirror), Some(world), ids, (budget, deadline))?;
                    }
                    state.refresh_rows(conn, mirror, deadline)?;
                    state.publish(tab, ids, recording, 0)?;
                    published = true;
                }
                if !published && state.refresh_rows(conn, mirror, deadline)? {
                    state.publish(tab, ids, recording, 0)?;
                }
                Ok(())
            })
            .unwrap_or(Ok(()))
    }

    pub(super) fn model_look(
        &self,
        tab: &TabId,
        root: Option<NodeId>,
        since: Option<u64>,
    ) -> Result<Look, AppError> {
        let state = self.tabs.get(tab).ok_or_else(|| AppError::stale_ref(tab))?;
        let mut model = state
            .history
            .current()
            .cloned()
            .ok_or_else(|| AppError::internal("Mirror has no readable document"))?;
        if let Some(root) = root {
            super::scope::scope(&mut model, root)?;
        }
        Ok(Look {
            model,
            since: since.map(|from| state.history.changes_since(from)),
        })
    }
}

impl Frame {
    fn refresh(
        &mut self,
        (conn, mirror, deadline): (&mut CdpConnection, &Mirror, Deadline),
        impact: &Impact,
        ids: &mut MirrorModelStore,
        tab: &TabId,
    ) -> Result<(), AppError> {
        for id in &impact.removed {
            self.facts.remove(id);
        }
        let dirty = impact
            .touched
            .iter()
            .chain(&impact.added)
            .copied()
            .filter(|id| {
                self.dom
                    .nodes
                    .get(id)
                    .is_some_and(|node| node.tag.is_some())
            });
        self.facts
            .extend(read_facts(conn, mirror, &self.world, dirty, deadline)?);
        let ax = self
            .ax
            .refresh((conn, mirror, &self.world), &self.dom, impact, deadline)?;
        let input = Input {
            tab,
            frame: &self.world.frame_id,
            dom: &self.dom,
            facts: &self.facts,
            ax: &self.ax,
        };
        self.projection.invalidate(&input, impact, &ax, ids);
        Ok(())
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
    let mut result = HashMap::new();
    for wave in ids.chunks(512) {
        result.extend(
            mirror
                .facts(conn, &world.frame_id, wave, deadline)?
                .into_iter()
                .map(|facts| (facts.id, facts)),
        );
    }
    Ok(result)
}

pub(super) fn graft(
    items: &mut [Item],
    dialogs: &mut Vec<Item>,
    mounts: &HashMap<NodeId, String>,
    fragments: &mut BTreeMap<String, super::project::Fragment>,
    shown: &mut usize,
) {
    for item in items {
        if let Item::Block(block) = item {
            if let Some(child) = mounts
                .get(&block.id)
                .and_then(|frame| fragments.remove(frame))
            {
                block.items = child.items;
                dialogs.extend(child.dialogs);
                *shown += 1;
            }
            graft(&mut block.items, dialogs, mounts, fragments, shown);
        }
    }
}

pub(super) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
