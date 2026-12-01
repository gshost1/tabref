use std::collections::HashMap;

use serde_json::Value;

use super::binding_sessions::BindingSessions;
use super::cdp_event::CdpEvent;
use super::connection::CdpConnection;

const BYTE_CAP: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingCall {
    pub session_id: Option<String>,
    pub context_id: u64,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BindingEvent {
    Call(BindingCall),
    Lifecycle(CdpEvent),
}

#[derive(Default)]
struct BindingCalls {
    events: Vec<BindingEvent>,
    bytes: usize,
    overflowed: bool,
    sessions: Option<BindingSessions>,
}

pub(super) struct BindingQueue {
    names: HashMap<String, BindingCalls>,
    bytes: usize,
    cap: usize,
}

impl Default for BindingQueue {
    fn default() -> Self {
        Self {
            names: HashMap::new(),
            bytes: 0,
            cap: BYTE_CAP,
        }
    }
}

impl BindingQueue {
    pub(super) fn route_lifecycle(&mut self, event: &CdpEvent) {
        for queue in self.names.values_mut() {
            if queue
                .sessions
                .as_mut()
                .is_some_and(|sessions| sessions.observe(event))
            {
                queue.events.push(BindingEvent::Lifecycle(event.clone()));
            }
        }
    }

    pub(super) fn route(&mut self, event: &mut CdpEvent) -> bool {
        if event.method != "Runtime.bindingCalled" {
            return false;
        }
        let Some(queue) = event.params["name"]
            .as_str()
            .and_then(|name| self.names.get_mut(name))
        else {
            return false;
        };
        let (Some(context_id), Value::String(payload)) = (
            event.params["executionContextId"].as_u64(),
            event.params["payload"].take(),
        ) else {
            queue.overflowed = true;
            return true;
        };
        let bytes = size_of::<BindingEvent>()
            + payload.capacity()
            + event.session_id.as_ref().map_or(0, String::capacity);
        if queue.overflowed || bytes > self.cap - self.bytes {
            queue.overflowed = true;
        } else {
            self.bytes += bytes;
            queue.bytes += bytes;
            queue.events.push(BindingEvent::Call(BindingCall {
                session_id: event.session_id.take(),
                context_id,
                payload,
            }));
        }
        true
    }
}

impl CdpConnection {
    pub const BINDING_DOM_DEPTH: u64 = 64;

    pub(super) fn note_dom_reset(&mut self, method: &str, session: Option<&str>) {
        if matches!(
            method,
            "DOM.getDocument" | "DOM.getFlattenedDocument" | "DOM.disable" | "DOM.enable"
        ) && let Some(session) = session
            && (method != "DOM.enable" || !self.ledger.dom_enabled(session))
            && let Some(bindings) = self.bindings.as_deref_mut()
        {
            bindings.route_lifecycle(&CdpEvent {
                method: "DOM.bindingInvalidated".into(),
                params: serde_json::json!({"method":method}),
                session_id: Some(session.to_owned()),
            });
        }
    }

    /// Re-enable DOM and bind the pierced document after a binding watcher has
    /// reported invalidation. The watcher reconciles this reply itself, so
    /// these two recovery requests do not enqueue another invalidation for it.
    pub fn recover_binding_document(
        &mut self,
        session: &str,
        deadline: tabref_core::Deadline,
    ) -> Result<Value, tabref_core::AppError> {
        if !self.ledger.dom_enabled(session) {
            let enable = self.send_request(
                ("DOM.enable", serde_json::json!({})),
                Some(session),
                deadline,
                false,
            )?;
            self.reply(enable, deadline)?;
        }
        let document = self.send_request(
            (
                "DOM.getDocument",
                serde_json::json!({"depth":Self::BINDING_DOM_DEPTH,"pierce":true}),
            ),
            Some(session),
            deadline,
            false,
        )?;
        self.replies.mark_raw(document);
        self.reply(document, deadline)
    }
}

impl CdpConnection {
    /// Routes future calls for this binding outside the general event buffer.
    pub fn register_binding(&mut self, name: impl Into<String>) {
        self.bindings
            .get_or_insert_with(Box::default)
            .names
            .entry(name.into())
            .or_default();
    }

    /// Drains queued calls for this binding in arrival order.
    pub fn take_binding_calls(&mut self, name: &str) -> Vec<BindingCall> {
        let mut calls = Vec::new();
        if let Some(queue) = self.drain_binding(name) {
            let mut lifecycle = Vec::new();
            for event in std::mem::take(&mut queue.events) {
                match event {
                    BindingEvent::Call(call) => calls.push(call),
                    event => lifecycle.push(event),
                }
            }
            queue.events = lifecycle;
        }
        calls
    }

    /// Drains binding calls and watched lifecycle messages in wire order.
    pub fn take_binding_events(&mut self, name: &str) -> Vec<BindingEvent> {
        self.drain_binding(name)
            .map_or_else(Vec::new, |queue| std::mem::take(&mut queue.events))
    }

    fn drain_binding(&mut self, name: &str) -> Option<&mut BindingCalls> {
        let bindings = self.bindings.as_deref_mut()?;
        let queue = bindings.names.get_mut(name)?;
        bindings.bytes -= std::mem::take(&mut queue.bytes);
        Some(queue)
    }

    /// Watches the given world and iframe lifecycle underneath a page session.
    pub fn watch_binding_sessions(&mut self, name: &str, session: &str, world: &str) {
        self.bindings
            .get_or_insert_with(Box::default)
            .names
            .entry(name.to_owned())
            .or_default()
            .sessions = Some(BindingSessions::new(session, world));
    }

    /// Whether auto-attach on the session is owned by a binding watcher.
    pub fn has_binding_session(&self, session: &str) -> bool {
        self.binding_sessions()
            .any(|sessions| sessions.contains(session))
    }

    /// Marks an iframe attachment as available to the legacy reader.
    pub fn ready_binding_child(&mut self, name: &str, session: &str) {
        if let Some(sessions) = self
            .bindings
            .as_deref_mut()
            .and_then(|bindings| bindings.names.get_mut(name))
            .and_then(|queue| queue.sessions.as_mut())
        {
            sessions.ready(session);
        }
    }

    /// Returns live, resumed children of a watched session, without draining events.
    pub fn binding_children(&self, parent: &str) -> Vec<CdpEvent> {
        self.binding_sessions()
            .flat_map(|sessions| sessions.children(parent))
            .collect()
    }

    /// Returns all watched iframe attachments and their readiness.
    pub fn binding_attachments(&self, name: &str) -> Vec<(CdpEvent, bool)> {
        self.bindings
            .as_deref()
            .and_then(|bindings| bindings.names.get(name))
            .and_then(|queue| queue.sessions.as_ref())
            .map_or_else(Vec::new, |sessions| {
                sessions
                    .attachments()
                    .map(|(event, ready)| (event.clone(), ready))
                    .collect()
            })
    }

    /// Returns iframe attachments under this parent that are not ready to read.
    pub fn unready_binding_children(&self, parent: &str) -> Vec<CdpEvent> {
        self.binding_sessions()
            .flat_map(|sessions| sessions.attachments())
            .filter(|(event, ready)| !ready && event.session_id.as_deref() == Some(parent))
            .map(|(event, _)| event.clone())
            .collect()
    }

    fn binding_sessions(&self) -> impl Iterator<Item = &BindingSessions> {
        self.bindings
            .iter()
            .flat_map(|bindings| bindings.names.values())
            .filter_map(|queue| queue.sessions.as_ref())
    }

    /// Reports lost calls and allows new calls for this binding to queue.
    pub fn take_binding_overflow(&mut self, name: &str) -> bool {
        self.bindings
            .as_deref_mut()
            .and_then(|bindings| bindings.names.get_mut(name))
            .is_some_and(|queue| std::mem::take(&mut queue.overflowed))
    }

    /// Stops dedicated routing and releases any calls still queued.
    pub fn unregister_binding(&mut self, name: &str) {
        if let Some(bindings) = self.bindings.as_deref_mut()
            && let Some(queue) = bindings.names.remove(name)
        {
            bindings.bytes -= queue.bytes;
        }
    }
}

#[cfg(test)]
#[path = "binding_queue_tests.rs"]
mod tests;
