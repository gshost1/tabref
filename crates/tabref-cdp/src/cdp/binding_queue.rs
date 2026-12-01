use std::collections::HashMap;

use serde_json::Value;

use super::cdp_event::CdpEvent;
use super::connection::CdpConnection;

const BYTE_CAP: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingCall {
    pub session_id: Option<String>,
    pub context_id: u64,
    pub payload: String,
}

#[derive(Default)]
struct BindingCalls {
    calls: Vec<BindingCall>,
    bytes: usize,
    overflowed: bool,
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
        let bytes = size_of::<BindingCall>()
            + payload.capacity()
            + event.session_id.as_ref().map_or(0, String::capacity);
        if queue.overflowed || bytes > self.cap - self.bytes {
            queue.overflowed = true;
        } else {
            self.bytes += bytes;
            queue.bytes += bytes;
            queue.calls.push(BindingCall {
                session_id: event.session_id.take(),
                context_id,
                payload,
            });
        }
        true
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
        let Some(bindings) = self.bindings.as_deref_mut() else {
            return Vec::new();
        };
        bindings.names.get_mut(name).map_or_else(Vec::new, |queue| {
            bindings.bytes -= std::mem::take(&mut queue.bytes);
            std::mem::take(&mut queue.calls)
        })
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
