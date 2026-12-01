use std::collections::VecDeque;

use serde::Deserialize;
use tabref_cdp::{CdpConnection, PageSession};
use tabref_core::{AppError, Deadline, ErrorCode, contract::TabId};

use crate::mirror::{
    FrameWorld, Mirror, MirrorEvent, MirrorEventKind, NodeId, OBSERVER, VisibilityFact,
    missing_context,
};

pub(super) const MAX_SEED_ATTEMPTS: u8 = 3;

use super::{
    MirrorEngine, MirrorModelStore,
    ax::AxWork,
    delivery::with_failed_frame,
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
    modal: bool,
    pub(super) viewport: [f64; 2],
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
        let result = self
            .connection
            .with_tab(tab, |conn, page, mirror, _| {
                loop {
                    if deadline.is_expired() {
                        return Err(deadline.timeout_error());
                    }
                    if let Some((key, work)) = &mut state.refresh {
                        if let Some(frame) = state.frames.get_mut(key)
                            && mirror.frames().any(|world| world == &frame.world)
                        {
                            match frame.resume((conn, mirror, deadline), work, ids, tab) {
                                Ok(()) => {
                                    let uncovered = work.impact.uncovered;
                                    state.mark_dirty(uncovered);
                                }
                                Err(error) if missing_context(&error) => {}
                                Err(error) => return Err(error),
                            }
                        }
                        state.refresh = None;
                    }
                    if state.events.is_empty() {
                        break;
                    }
                    state.step((conn, page, mirror), ids, (budget, deadline))?;
                }
                let missing: Vec<_> = mirror
                    .frames()
                    .filter(|world| state.needs_seed(world))
                    .cloned()
                    .collect();
                for world in missing {
                    state.seed_frame((conn, page, mirror), world, ids, (budget, deadline))?;
                }
                let mut incomplete = mirror.frames().any(|world| state.needs_seed(world));
                let mut environments = Vec::new();
                let mut modal_changed = false;
                let mut modal_open = false;
                for (key, frame) in &state.frames {
                    if !mirror.frames().any(|world| world == &frame.world) {
                        continue;
                    }
                    let next: Environment =
                        match frame
                            .world
                            .read(conn, &format!("{OBSERVER}.environment()"), deadline)
                        {
                            Ok(next) => next,
                            Err(error) if missing_context(&error) => {
                                incomplete = true;
                                continue;
                            }
                            Err(error) => return Err(with_failed_frame(error, key)),
                        };
                    modal_changed |= frame
                        .environment
                        .as_ref()
                        .map_or(next.modal, |last| last.modal != next.modal);
                    modal_open |= next.modal;
                    environments.push((key.clone(), next));
                }
                modal_changed |= state.modal_open != modal_open;
                for (key, next) in environments {
                    let Some(frame) = state.frames.get_mut(&key) else {
                        continue;
                    };
                    let mut impact = Impact::default();
                    if modal_changed {
                        frame.ax = super::ax::AxCache::load(
                            conn,
                            mirror,
                            &frame.world,
                            &frame.dom,
                            deadline,
                        )?;
                        impact.whole_document = true;
                    }
                    frame.ax.modal = modal_open;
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
                    if impact.whole_document || !impact.touched.is_empty() {
                        let mut work = frame.begin(impact);
                        if let Err(error) =
                            frame.resume((conn, mirror, deadline), &mut work, ids, tab)
                        {
                            state.refresh = Some((key.clone(), work));
                            return Err(error);
                        }
                        state.publish_pending.get_or_insert(0);
                    }
                    frame.environment = Some(next);
                }
                if state.modal_open != modal_open {
                    state.modal_open = modal_open;
                    state.mark_dirty(0);
                }
                if state.refresh_rows(conn, mirror, deadline)? || state.publish_pending.is_some() {
                    state.publish(tab, ids, recording, state.publish_pending.unwrap_or(0))?;
                }
                state.publish_pending = None;
                Ok(incomplete)
            })
            .unwrap_or(Ok(false));
        state.process_dirty = result.as_ref().map_or(true, |incomplete| *incomplete);
        result.map(|_| ())
    }
}

impl Tab {
    pub(super) fn needs_seed(&self, world: &FrameWorld) -> bool {
        self.frames
            .get(&world.frame_id)
            .is_none_or(|frame| &frame.world != world)
            && !self
                .seed_failures
                .get(&world.frame_id)
                .is_some_and(|(failed, count)| failed == world && *count == MAX_SEED_ATTEMPTS)
    }

    fn seed_frame(
        &mut self,
        (conn, page, mirror): (&mut CdpConnection, &PageSession, &mut Mirror),
        world: FrameWorld,
        ids: &mut MirrorModelStore,
        (budget, deadline): (usize, Deadline),
    ) -> Result<(), AppError> {
        let key = world.frame_id.clone();
        let attempts = self
            .seed_failures
            .get(&key)
            .filter(|(last, _)| last == &world)
            .map_or(0, |(_, count)| *count);
        if attempts == MAX_SEED_ATTEMPTS {
            return Ok(());
        }
        match self.seed(
            (conn, page, mirror),
            Some(world.clone()),
            ids,
            (budget, deadline),
        ) {
            Ok(()) => {
                self.seed_failures.remove(&key);
                self.mark_dirty(0);
            }
            Err(error) => {
                if error.code == ErrorCode::Timeout {
                    return Err(error);
                }
                let attempts = attempts + 1;
                if attempts < MAX_SEED_ATTEMPTS {
                    self.seed_failures.insert(key, (world, attempts));
                    return if missing_context(&error) {
                        Ok(())
                    } else {
                        Err(error)
                    };
                }
                self.frames.remove(&key);
                ids.forget_frame(&page.target_id, &key);
                if key == page.target_id {
                    self.roots = None;
                }
                self.seed_failures.insert(key, (world, attempts));
                self.mark_dirty(0);
            }
        }
        Ok(())
    }

    pub(super) fn mark_dirty(&mut self, uncovered: u32) {
        let pending = self.publish_pending.get_or_insert(0);
        *pending = pending.saturating_add(uncovered);
    }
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
            MirrorEventKind::Hello(hello) => {
                if self
                    .frames
                    .get(&key)
                    .is_none_or(|frame| frame.dom.doc != hello.doc)
                    && let Some(world) = current
                {
                    self.seed_frame((conn, page, mirror), world, ids, (budget, deadline))?;
                }
            }
            MirrorEventKind::Resync(resync) => {
                if self
                    .frames
                    .get(&key)
                    .is_none_or(|frame| frame.dom.doc != resync.doc || frame.dom.seq < resync.seq)
                    && let Some(world) = current
                {
                    self.seed_frame((conn, page, mirror), world, ids, (budget, deadline))?;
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
                self.seed_failures.remove(&key);
                self.frames.remove(&key);
                ids.forget_frame(&page.target_id, &key);
                self.mark_dirty(0);
            }
            MirrorEventKind::ShadowCoverage(_) => {
                if let Some(frame) = self.frames.get_mut(&key) {
                    frame.shadow_gap = true;
                    self.mark_dirty(0);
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
        let mut facts: VecDeque<_> = impact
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
        for VisibilityFact(id, display, visibility, content_visibility, hidden) in
            std::mem::take(&mut impact.visibility)
        {
            if let Some(fact) = self.facts.get_mut(&id) {
                fact.display = display;
                fact.visibility = visibility;
                fact.content_visibility = content_visibility;
                fact.hidden = hidden;
                if self.dom.nodes[&id].tag.as_deref() == Some("iframe") {
                    facts.push_back(id);
                }
                impact.touched.insert(id);
            }
        }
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
            .resume_refresh((conn, &self.world), &self.dom, &mut refresh.ax, deadline)?;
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
