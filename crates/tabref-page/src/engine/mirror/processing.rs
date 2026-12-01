use std::collections::VecDeque;

use serde::Deserialize;
use tabref_cdp::{CdpConnection, PageSession};
use tabref_core::{AppError, Deadline, contract::TabId};

use crate::mirror::{Mirror, MirrorEvent, MirrorEventKind, NodeId, OBSERVER};

use super::{
    MirrorEngine, MirrorModelStore,
    ax::AxWork,
    live::{Frame, Tab, read_facts},
    project::Input,
    replay::Impact,
};

pub(super) struct Refresh {
    impact: Impact,
    facts: VecDeque<NodeId>,
    ax: AxWork,
}

#[derive(Deserialize)]
pub(super) struct Environment {
    active: Option<NodeId>,
    layout: String,
}

impl MirrorEngine {
    pub(super) fn process(
        &mut self,
        tab: &TabId,
        events: Vec<MirrorEvent>,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let Some(state) = self.tabs.get_mut(tab) else {
            return Ok(());
        };
        state.events.extend(events);
        let ids = &mut self.ids;
        let recording = &self.recording;
        let budget = self.config.node_budget_per_frame;
        self.connection
            .with_tab(tab, |conn, page, mirror, _| {
                loop {
                    if deadline.is_expired() {
                        return Err(deadline.timeout_error());
                    }
                    if let Some((key, work)) = &mut state.refresh {
                        if let Some(frame) = state.frames.get_mut(key)
                            && mirror.frames().any(|world| world == &frame.world)
                        {
                            frame.resume((conn, mirror, deadline), work, ids, tab)?;
                            state.publish_pending = Some(work.impact.uncovered);
                        }
                        state.refresh = None;
                    }
                    if let Some(uncovered) = state.publish_pending {
                        state.refresh_rows(conn, mirror, deadline)?;
                        state.publish(tab, ids, recording, uncovered)?;
                        state.publish_pending = None;
                    }
                    if state.events.is_empty() {
                        break;
                    }
                    state.step((conn, page, mirror), ids, (budget, deadline))?;
                }
                let missing: Vec<_> = mirror
                    .frames()
                    .filter(|world| !state.frames.contains_key(&world.frame_id))
                    .cloned()
                    .collect();
                let changed = !missing.is_empty();
                for world in missing {
                    state.seed((conn, page, mirror), Some(world), ids, (budget, deadline))?;
                    state.publish_pending = Some(0);
                }
                for (key, frame) in &mut state.frames {
                    let next: Environment =
                        frame
                            .world
                            .read(conn, &format!("{OBSERVER}.environment()"), deadline)?;
                    let mut impact = Impact::default();
                    if frame
                        .environment
                        .as_ref()
                        .is_some_and(|last| last.layout != next.layout)
                    {
                        impact.whole_document = true;
                    }
                    let previous = frame.environment.as_ref().and_then(|last| last.active);
                    if previous != next.active {
                        impact
                            .touched
                            .extend(previous.into_iter().chain(next.active));
                    }
                    frame.environment = Some(next);
                    if impact.whole_document || !impact.touched.is_empty() {
                        let mut work = frame.begin(impact);
                        if let Err(error) =
                            frame.resume((conn, mirror, deadline), &mut work, ids, tab)
                        {
                            state.refresh = Some((key.clone(), work));
                            return Err(error);
                        }
                        state.publish_pending = Some(0);
                    }
                }
                if state.refresh_rows(conn, mirror, deadline)?
                    || changed
                    || state.publish_pending.is_some()
                {
                    state.publish(tab, ids, recording, 0)?;
                }
                state.publish_pending = None;
                Ok(())
            })
            .unwrap_or(Ok(()))
    }
}

impl Tab {
    fn step(
        &mut self,
        (conn, page, mirror): (&mut CdpConnection, &PageSession, &mut Mirror),
        ids: &mut MirrorModelStore,
        (budget, deadline): (usize, Deadline),
    ) -> Result<(), AppError> {
        let Some(event) = self.events.front() else {
            return Ok(());
        };
        let key = event.frame_id.clone();
        let current = mirror.frames().find(|world| world.frame_id == key).cloned();
        match &event.kind {
            MirrorEventKind::Hello(hello) if current.is_some() => {
                if self
                    .frames
                    .get(&key)
                    .is_none_or(|frame| frame.dom.doc != hello.doc)
                {
                    self.seed((conn, page, mirror), current, ids, (budget, deadline))?;
                    self.publish_pending = Some(0);
                }
            }
            MirrorEventKind::Resync(resync) if current.is_some() => {
                if self
                    .frames
                    .get(&key)
                    .is_none_or(|frame| frame.dom.doc != resync.doc || frame.dom.seq < resync.seq)
                {
                    self.seed((conn, page, mirror), current, ids, (budget, deadline))?;
                    self.publish_pending = Some(0);
                }
            }
            MirrorEventKind::Batch(_) => {
                let Some(MirrorEvent {
                    kind: MirrorEventKind::Batch(batch),
                    ..
                }) = self.events.pop_front()
                else {
                    return Ok(());
                };
                if let Some(frame) = self.frames.get_mut(&key) {
                    match frame.dom.replay(batch) {
                        Ok(Some(impact)) => self.refresh = Some((key, frame.begin(impact))),
                        Ok(None) => {}
                        Err(error) => {
                            self.frames.remove(&key);
                            ids.forget_frame(&page.target_id, &key);
                            if key == page.target_id {
                                self.roots = None;
                            }
                            return Err(error);
                        }
                    }
                }
                return Ok(());
            }
            MirrorEventKind::FrameGone if current.is_none() => {
                self.frames.remove(&key);
                ids.forget_frame(&page.target_id, &key);
                self.publish_pending = Some(0);
            }
            MirrorEventKind::ShadowCoverage(_) => {
                if let Some(frame) = self.frames.get_mut(&key) {
                    frame.shadow_gap = true;
                    self.publish_pending = Some(0);
                }
            }
            _ => {}
        }
        self.events.pop_front();
        Ok(())
    }
}

impl Frame {
    fn begin(&mut self, mut impact: Impact) -> Refresh {
        if impact.whole_document {
            impact.touched.extend(self.dom.nodes.keys().copied());
        } else {
            impact
                .touched
                .extend(self.dom.descendants(impact.subtree.iter().copied()));
        }
        for id in &impact.removed {
            self.facts.remove(id);
        }
        let facts = impact
            .touched
            .union(&impact.added)
            .copied()
            .filter(|id| {
                self.dom
                    .nodes
                    .get(id)
                    .is_some_and(|node| node.tag.is_some())
            })
            .collect();
        let ax = self.ax.begin_refresh(&self.dom, &impact);
        Refresh { impact, facts, ax }
    }

    fn resume(
        &mut self,
        (conn, mirror, deadline): (&mut CdpConnection, &Mirror, Deadline),
        refresh: &mut Refresh,
        ids: &mut MirrorModelStore,
        tab: &TabId,
    ) -> Result<(), AppError> {
        if !refresh.facts.is_empty() {
            self.facts.extend(read_facts(
                conn,
                mirror,
                &self.world,
                refresh.facts.iter().copied(),
                deadline,
            )?);
            refresh.facts.clear();
        }
        self.ax
            .resume_refresh((conn, mirror, &self.world), &mut refresh.ax, deadline)?;
        self.projection.invalidate(
            &Input {
                tab,
                frame: &self.world.frame_id,
                dom: &self.dom,
                facts: &self.facts,
                ax: &self.ax,
            },
            &refresh.impact,
            refresh.ax.dirty(),
            ids,
        );
        Ok(())
    }
}
