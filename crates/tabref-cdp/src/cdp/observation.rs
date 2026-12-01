use std::collections::{HashMap, HashSet, VecDeque};

use super::{cdp_event::CdpEvent, connection::CdpConnection};

#[derive(Default)]
pub(super) struct Observations(HashMap<String, Subscription>);

struct Subscription {
    sessions: HashSet<String>,
    browser_events: bool,
    methods: &'static [&'static str],
    cap: usize,
    events: VecDeque<CdpEvent>,
    dropped: u64,
}

impl Observations {
    pub(super) fn route(&mut self, event: &CdpEvent) {
        for observation in self.0.values_mut() {
            if !event
                .session_id
                .as_ref()
                .map_or(observation.browser_events, |session| {
                    observation.sessions.contains(session)
                })
                || !observation.methods.contains(&event.method.as_str())
            {
                continue;
            }
            if observation.events.len() == observation.cap {
                observation.events.pop_front();
                observation.dropped = observation.dropped.saturating_add(1);
            }
            if observation.cap != 0 {
                observation.events.push_back(event.clone());
            }
        }
    }
}

impl CdpConnection {
    /// Copies matching future events to a bounded queue without changing
    /// legacy buffering. Updating an existing subscription keeps its queue.
    pub fn observe_events(
        &mut self,
        name: &str,
        sessions: HashSet<String>,
        methods: &'static [&'static str],
        cap: usize,
    ) {
        let observation = self
            .observations
            .get_or_insert_with(Box::default)
            .0
            .entry(name.to_owned())
            .or_insert_with(|| Subscription {
                sessions: HashSet::new(),
                browser_events: false,
                methods,
                cap,
                events: VecDeque::new(),
                dropped: 0,
            });
        observation.sessions = sessions;
        observation.methods = methods;
        observation.cap = cap;
        while observation.events.len() > cap {
            observation.events.pop_front();
            observation.dropped = observation.dropped.saturating_add(1);
        }
    }

    /// Also accepts sessionless events that match this subscription's methods.
    pub fn observe_browser_events(&mut self, name: &str) {
        if let Some(feed) = self
            .observations
            .as_deref_mut()
            .and_then(|feeds| feeds.0.get_mut(name))
        {
            feed.browser_events = true;
        }
    }

    /// Drains events in wire order and returns the cumulative drop count.
    pub fn take_observed_events(&mut self, name: &str) -> (Vec<CdpEvent>, u64) {
        self.observations
            .as_deref_mut()
            .and_then(|feeds| feeds.0.get_mut(name))
            .map_or_else(
                || (Vec::new(), 0),
                |feed| (feed.events.drain(..).collect(), feed.dropped),
            )
    }

    pub fn remove_event_observer(&mut self, name: &str) {
        if let Some(feeds) = self.observations.as_deref_mut() {
            feeds.0.remove(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tabref_core::Deadline;

    use super::*;
    use crate::ScriptedTransport;

    #[test]
    fn observes_every_matching_event_without_changing_legacy_eviction() {
        let mut transport = ScriptedTransport::new();
        for i in 0..1200 {
            transport = transport.push_inbound(json!({
                "method":"Runtime.consoleAPICalled", "sessionId":"S", "params":{"i":i}
            }));
        }
        transport = transport
            .push_inbound(json!({"method":"Runtime.consoleAPICalled","sessionId":"other"}))
            .push_inbound(json!({"method":"Runtime.exceptionThrown","sessionId":"S"}));
        let mut conn = CdpConnection::new(transport.boxed());
        let sessions = HashSet::from(["S".to_owned()]);
        conn.observe_events(
            "full",
            sessions.clone(),
            &["Runtime.consoleAPICalled"],
            1200,
        );
        conn.observe_events("small", sessions, &["Runtime.consoleAPICalled"], 2);
        conn.poll_pending(Deadline::after(1000).unwrap()).unwrap();
        let (full, dropped) = conn.take_observed_events("full");
        assert_eq!(dropped, 0);
        assert!(
            full.iter()
                .map(|event| event.params["i"].as_u64())
                .eq((0..1200).map(Some))
        );
        let (small, dropped) = conn.take_observed_events("small");
        assert_eq!(dropped, 1198);
        assert_eq!(small[0].params["i"], 1198);
        assert_eq!(small[1].params["i"], 1199);
        let legacy = conn.take_events();
        assert_eq!(legacy.len(), 1024);
        assert_eq!(legacy[0].params["i"], 178);
        assert_eq!(conn.dropped_event_count(), 178);
    }
}
