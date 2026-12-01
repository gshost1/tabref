use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use tabref_cdp::{BindingCall, BindingEvent, CdpConnection, PageSession};
use tabref_core::{AppError, Deadline};

use super::baseline::Baseline;
use super::injection::Injection;
use super::sequence::Sequence;
use super::wire::{Dump, Message, MessageHeader, MirrorEvent, MirrorEventKind, NodeId, Resync};

#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "uninstall.rs"]
mod uninstall;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameWorld {
    pub session_id: String,
    pub frame_id: String,
    pub context_id: u64,
}

pub struct Mirror {
    injection: Injection,
    frames: BTreeMap<String, FrameWorld>,
    contexts: HashMap<(String, u64), String>,
    seen_worlds: BTreeMap<String, FrameWorld>,
    sequences: HashMap<String, Sequence>,
    baselines: HashMap<String, Baseline>,
    pending: Vec<MirrorEvent>,
    ready: Vec<MirrorEvent>,
    shadow_retrack: BTreeSet<String>,
    shadow_unreadable: BTreeSet<String>,
    root_session: Option<String>,
}

impl Mirror {
    pub fn install(
        conn: &mut CdpConnection,
        tab: &PageSession,
        deadline: Deadline,
    ) -> Result<Self, AppError> {
        let mut mirror = Self::new();
        mirror.root_session = Some(tab.session_id.clone());
        mirror.shadow_retrack.insert(tab.session_id.clone());
        conn.watch_binding_sessions(mirror.binding_name(), &tab.session_id, mirror.world_name());
        let setup = mirror
            .injection
            .configure(conn, &tab.session_id, deadline)
            .and_then(|()| mirror.injection.ensure_existing(conn, tab, deadline))
            .and_then(|()| mirror.pump(conn, deadline));
        match setup {
            Ok(events) => {
                mirror.ready = events;
                Ok(mirror)
            }
            Err(error) => {
                let cleanup = Deadline::after(250).unwrap_or(deadline);
                let _ = mirror.cleanup(conn, cleanup);
                Err(error)
            }
        }
    }

    fn new() -> Self {
        Self {
            injection: Injection::new(),
            frames: BTreeMap::new(),
            contexts: HashMap::new(),
            seen_worlds: BTreeMap::new(),
            sequences: HashMap::new(),
            baselines: HashMap::new(),
            pending: Vec::new(),
            ready: Vec::new(),
            shadow_retrack: BTreeSet::new(),
            shadow_unreadable: BTreeSet::new(),
            root_session: None,
        }
    }

    pub fn frames(&self) -> impl Iterator<Item = &FrameWorld> {
        self.frames.values()
    }

    pub fn world_name(&self) -> &str {
        &self.injection.world
    }

    pub fn binding_name(&self) -> &str {
        &self.injection.binding
    }

    /// Before a frame's first dump, its events have no baseline to validate.
    /// Apply only events after the matching dump's sequence to that baseline.
    /// On error, processed events are retained for the next pump.
    pub fn pump(
        &mut self,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) -> Result<Vec<MirrorEvent>, AppError> {
        let mut first_error = conn.poll_pending(deadline).err();
        let mut retracked = false;
        let mut shadow_push_deadline = None;
        let mut skipped_shadow_sessions = BTreeSet::new();
        loop {
            let events = conn.take_binding_events(self.binding_name());
            if events.is_empty() {
                if !retracked {
                    retracked = true;
                    for session in std::mem::take(&mut self.shadow_retrack) {
                        if conn.has_binding_session(&session) && !conn.is_session_detached(&session)
                        {
                            self.track_document(conn, &session, deadline);
                        }
                    }
                    continue;
                }
                break;
            }
            for event in events {
                match event {
                    BindingEvent::Call(call) => self.on_call(call),
                    BindingEvent::Lifecycle(event) => {
                        let limit = if event.method == "DOM.shadowRootPushed" {
                            let limit = *shadow_push_deadline
                                .get_or_insert_with(|| deadline.capped(Duration::from_millis(50)));
                            if limit.is_expired() {
                                skipped_shadow_sessions.extend(event.session_id);
                                continue;
                            }
                            limit
                        } else {
                            deadline
                        };
                        if let Err(error) = self.on_lifecycle(conn, event, limit) {
                            first_error.get_or_insert(error);
                        }
                    }
                }
            }
        }
        for session in skipped_shadow_sessions {
            self.report_shadow_coverage(&session, "shadow_push_budget");
        }
        if conn.take_binding_overflow(self.binding_name()) {
            for world in self.frames.values() {
                let overflow = self
                    .sequences
                    .entry(world.frame_id.clone())
                    .or_default()
                    .binding_overflow();
                self.pending
                    .push(world.event(MirrorEventKind::Resync(overflow)));
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        let mut events = std::mem::take(&mut self.pending);
        self.report_added_opaque(conn, &mut events, deadline);
        let mut ready = std::mem::take(&mut self.ready);
        ready.append(&mut events);
        Ok(ready)
    }

    pub(super) fn world(&self, frame: &str) -> Result<&FrameWorld, AppError> {
        self.frames
            .get(frame)
            .ok_or_else(|| AppError::stale_ref(frame))
    }

    pub(super) fn enqueue(&mut self, event: MirrorEvent) {
        self.pending.push(event);
    }

    pub(super) fn invalidate_shadow_tracking(&mut self, session: &str, reason: &str) {
        self.shadow_unreadable.remove(session);
        self.report_shadow_coverage(session, reason);
        self.shadow_retrack.insert(session.to_owned());
    }

    pub(super) fn report_unreadable_shadow_reply(&mut self, session: &str) {
        if !self.shadow_unreadable.contains(session)
            && self.frames().any(|world| world.session_id == session)
        {
            self.report_shadow_coverage(session, "shadow_document_unreadable");
            self.shadow_unreadable.insert(session.to_owned());
        }
    }

    pub(super) fn clear_shadow_tracking(&mut self, session: &str) {
        self.shadow_retrack.remove(session);
        self.shadow_unreadable.remove(session);
    }

    pub(super) fn retrack_after_unreadable_dom_event(&mut self, session: &str) {
        self.report_shadow_coverage(session, "shadow_dom_event_unreadable");
        if !self.shadow_unreadable.contains(session) {
            self.shadow_retrack.insert(session.to_owned());
        }
    }

    pub(super) fn record_baseline(&mut self, frame: &str, dump: &Dump) {
        self.baselines.insert(frame.to_owned(), Baseline::new(dump));
    }

    pub(super) fn baseline_contains(&self, frame: &str, id: NodeId) -> bool {
        self.baselines
            .get(frame)
            .is_some_and(|baseline| baseline.contains(id))
    }

    pub(super) fn is_current_document(&self, frame: &str, doc: &str) -> bool {
        self.current_document(frame) == Some(doc)
    }

    pub(super) fn current_document(&self, frame: &str) -> Option<&str> {
        self.sequences.get(frame).and_then(Sequence::document)
    }

    pub(super) fn shadow_resync(&self, frame: &str, reason: &str) -> Resync {
        self.sequences.get(frame).map_or_else(
            || Sequence::default().resync(reason),
            |sequence| sequence.resync(reason),
        )
    }

    fn on_call(&mut self, call: BindingCall) {
        let session = call.session_id.unwrap_or_default();
        let frame = self.contexts.get(&(session.clone(), call.context_id));
        let world = frame
            .and_then(|frame| self.frames.get(frame))
            .filter(|world| world.context_id == call.context_id && world.session_id == session);
        let Some(world) = world else {
            let header = serde_json::from_str::<MessageHeader>(&call.payload).unwrap_or_default();
            self.pending.push(MirrorEvent {
                session_id: session,
                frame_id: frame.cloned().unwrap_or_default(),
                kind: MirrorEventKind::Resync(Resync {
                    doc: header.doc,
                    seq: header.seq,
                    reason: "unknown_context".to_owned(),
                }),
            });
            return;
        };
        let sequence = self.sequences.entry(world.frame_id.clone()).or_default();
        let mut kind = match serde_json::from_str::<Message>(&call.payload) {
            Ok(message) => sequence.accept(message),
            Err(_) => MirrorEventKind::Resync(sequence.malformed(&call.payload)),
        };
        if let MirrorEventKind::Batch(batch) = &kind
            && let Some(baseline) = self.baselines.get_mut(&world.frame_id)
            && !baseline.accepts(batch)
        {
            kind = MirrorEventKind::Resync(sequence.resync("unknown_id"));
        }
        self.pending.push(world.event(kind));
    }

    fn drop_session(&mut self, session: &str) {
        let ids: Vec<_> = self
            .contexts
            .keys()
            .filter_map(|(owner, id)| (owner == session).then_some(*id))
            .collect();
        for id in ids {
            self.drop_context(session, id);
        }
    }

    fn drop_context(&mut self, session: &str, id: u64) {
        if let Some(frame) = self.contexts.remove(&(session.to_owned(), id))
            && self
                .frames
                .get(&frame)
                .is_some_and(|world| world.context_id == id && world.session_id == session)
        {
            self.frames.remove(&frame);
        }
    }

    fn frame_gone(&mut self, frame: &str) {
        if let Some(world) = self.seen_worlds.remove(frame) {
            self.drop_context(&world.session_id, world.context_id);
            self.reset_frame_document(&world.session_id, frame);
            self.pending.push(world.event(MirrorEventKind::FrameGone));
        }
    }

    fn reset_frame_document(&mut self, session: &str, frame: &str) {
        self.sequences.remove(frame);
        self.baselines.remove(frame);
        self.shadow_unreadable.remove(session);
    }
}

impl FrameWorld {
    pub(super) fn event(&self, kind: MirrorEventKind) -> MirrorEvent {
        MirrorEvent {
            session_id: self.session_id.clone(),
            frame_id: self.frame_id.clone(),
            kind,
        }
    }
}

#[cfg(test)]
#[path = "observer_tests.rs"]
mod tests;
