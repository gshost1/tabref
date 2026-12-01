use std::collections::{BTreeMap, HashMap};

use serde_json::json;
use tabref_cdp::{BindingCall, BindingEvent, CdpConnection, CdpEvent, PageSession, is_target_gone};
use tabref_core::{AppError, Deadline};

use super::baseline::Baseline;
use super::injection::{AUTO_ATTACH, Injection};
use super::sequence::Sequence;
use super::wire::{Dump, Message, MirrorEvent, MirrorEventKind, NodeId};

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
}

impl Mirror {
    pub fn install(
        conn: &mut CdpConnection,
        tab: &PageSession,
        deadline: Deadline,
    ) -> Result<Self, AppError> {
        let injection = Injection::new();
        conn.watch_binding_sessions(&injection.binding, &tab.session_id, &injection.world);
        let mut mirror = Self {
            injection,
            frames: BTreeMap::new(),
            contexts: HashMap::new(),
            seen_worlds: BTreeMap::new(),
            sequences: HashMap::new(),
            baselines: HashMap::new(),
            pending: Vec::new(),
        };
        let setup = mirror
            .injection
            .configure(conn, &tab.session_id, deadline)
            .and_then(|()| mirror.injection.ensure_existing(conn, tab, deadline))
            .and_then(|()| mirror.pump(conn, deadline));
        match setup {
            Ok(events) => {
                mirror.pending = events;
                Ok(mirror)
            }
            Err(error) => {
                let cleanup = Deadline::after(250).unwrap_or(deadline);
                let _ = conn.call(
                    AUTO_ATTACH,
                    json!({ "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true }),
                    Some(&tab.session_id),
                    cleanup,
                );
                conn.unregister_binding(&mirror.injection.binding);
                Err(error)
            }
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
    pub fn pump(
        &mut self,
        conn: &mut CdpConnection,
        deadline: Deadline,
    ) -> Result<Vec<MirrorEvent>, AppError> {
        conn.poll_pending(deadline)?;
        loop {
            let events = conn.take_binding_events(self.binding_name());
            if events.is_empty() {
                break;
            }
            for event in events {
                match event {
                    BindingEvent::Call(call) => self.on_call(call),
                    BindingEvent::Lifecycle(event) => self.on_lifecycle(conn, event, deadline)?,
                }
            }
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
        let mut events = std::mem::take(&mut self.pending);
        self.report_added_opaque(conn, &mut events, deadline);
        Ok(events)
    }

    pub(super) fn world(&self, frame: &str) -> Result<&FrameWorld, AppError> {
        self.frames
            .get(frame)
            .ok_or_else(|| AppError::stale_ref(frame))
    }

    pub(super) fn enqueue(&mut self, event: MirrorEvent) {
        self.pending.push(event);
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
        self.sequences.get(frame).and_then(Sequence::document) == Some(doc)
    }

    fn on_call(&mut self, call: BindingCall) {
        let Some(session) = call.session_id else {
            return;
        };
        let Some(frame) = self.contexts.get(&(session.clone(), call.context_id)) else {
            return;
        };
        let Some(world) = self.frames.get(frame) else {
            return;
        };
        if world.context_id != call.context_id || world.session_id != session {
            return;
        }
        let sequence = self.sequences.entry(frame.clone()).or_default();
        let mut kind = match serde_json::from_str::<Message>(&call.payload) {
            Ok(message) => sequence.accept(message),
            Err(_) => MirrorEventKind::Resync(sequence.resync("malformed_binding_payload")),
        };
        if let MirrorEventKind::Batch(batch) = &kind
            && let Some(baseline) = self.baselines.get_mut(frame)
            && !baseline.accepts(batch)
        {
            kind = MirrorEventKind::Resync(sequence.resync("unknown_id"));
        }
        self.pending.push(world.event(kind));
    }

    fn on_lifecycle(
        &mut self,
        conn: &mut CdpConnection,
        event: CdpEvent,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let session = event.session_id.as_deref().unwrap_or_default();
        match event.method.as_str() {
            "Target.attachedToTarget" => self.install_child(conn, &event, deadline)?,
            "Target.detachedFromTarget" => {
                if let Some(detached) = event.params["sessionId"].as_str() {
                    self.drop_session(detached);
                    let frames: Vec<_> = self
                        .seen_worlds
                        .values()
                        .filter(|world| world.session_id == detached)
                        .map(|world| world.frame_id.clone())
                        .collect();
                    for frame in frames {
                        self.frame_gone(&frame);
                    }
                }
            }
            "Runtime.executionContextCreated" => {
                let context = &event.params["context"];
                if let (Some(frame_id), Some(context_id)) = (
                    context
                        .pointer("/auxData/frameId")
                        .and_then(serde_json::Value::as_str),
                    context["id"].as_u64(),
                ) {
                    self.contexts
                        .insert((session.to_owned(), context_id), frame_id.to_owned());
                    let world = FrameWorld {
                        session_id: session.to_owned(),
                        frame_id: frame_id.to_owned(),
                        context_id,
                    };
                    self.seen_worlds.insert(frame_id.to_owned(), world.clone());
                    self.frames.insert(frame_id.to_owned(), world);
                }
            }
            "Runtime.executionContextDestroyed" => {
                if let Some(id) = event.params["executionContextId"].as_u64() {
                    self.drop_context(session, id);
                }
            }
            "Runtime.executionContextsCleared" => self.drop_session(session),
            "Page.frameDetached" if event.params["reason"] == "remove" => {
                if let Some(frame) = event.params["frameId"].as_str() {
                    self.frame_gone(frame);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn install_child(
        &self,
        conn: &mut CdpConnection,
        event: &CdpEvent,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let (Some(session), Some(target)) = (
            event.params["sessionId"].as_str(),
            event
                .params
                .pointer("/targetInfo/targetId")
                .and_then(serde_json::Value::as_str),
        ) else {
            return Ok(());
        };
        if conn.is_session_detached(session) {
            return Ok(());
        }
        let configured = self.injection.configure(conn, session, deadline);
        let resume = if event.params["waitingForDebugger"] == true {
            let resume_by = if configured.is_err() {
                Deadline::after(250).unwrap_or(deadline)
            } else {
                deadline
            };
            conn.call(
                "Runtime.runIfWaitingForDebugger",
                json!({}),
                Some(session),
                resume_by,
            )
            .map(|_| ())
        } else {
            Ok(())
        };
        let result = configured.and(resume).and_then(|()| {
            self.injection.ensure_existing(
                conn,
                &PageSession {
                    target_id: target.to_owned(),
                    session_id: session.to_owned(),
                },
                deadline,
            )
        });
        match result {
            Ok(()) => conn.ready_binding_child(self.binding_name(), session),
            Err(error) if is_target_gone(&error) => {}
            Err(error) => return Err(error),
        }
        Ok(())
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
            self.sequences.remove(frame);
            self.baselines.remove(frame);
            self.pending.push(world.event(MirrorEventKind::FrameGone));
        }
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
