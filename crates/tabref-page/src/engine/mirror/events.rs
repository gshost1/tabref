use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use serde_json::Value;
use tabref_core::contract::{EngineConfig, Event, EventCursor, EventSlice, redact_url};

use crate::CdpEvent;

#[derive(Default)]
pub(super) struct EventLog {
    cursor: EventCursor,
    events: VecDeque<(EventCursor, Event)>,
    requests: VecDeque<(EventCursor, Event)>,
    pending: HashMap<(String, String), Request>,
    observation_drops: u64,
    idle_since: Option<Instant>,
    idle_activity: Option<Instant>,
    frames: HashSet<String>,
    downloads: Vec<crate::DownloadRecord>,
    download_cursor: EventCursor,
}

struct Request {
    method: String,
    url: String,
    started: f64,
    tracked_since: Option<Instant>,
    response: Option<(f64, Option<u16>, u64)>,
    published: Option<EventCursor>,
}

impl EventLog {
    pub(super) fn watch_idle(&mut self, since: Option<Instant>) {
        self.idle_since = since;
        self.idle_activity = since;
    }

    pub(super) fn idle(&self, quiet: Duration, cap: Duration) -> bool {
        self.idle_activity
            .is_some_and(|last| last.elapsed() >= quiet)
            && !self.pending.values().any(|request| {
                request.tracked_since.is_some_and(|at| {
                    self.idle_since.is_some_and(|start| at >= start) && at.elapsed() < cap
                })
            })
    }

    pub(super) fn retain_sessions(&mut self, mut retain: impl FnMut(&str) -> bool) {
        self.pending.retain(|(session, _), _| retain(session));
    }

    pub(super) fn observation_drops(&mut self, total: u64) {
        self.cursor = self
            .cursor
            .saturating_add(total.saturating_sub(self.observation_drops));
        self.observation_drops = self.observation_drops.max(total);
    }

    pub(super) fn next_download(&mut self) -> Option<Event> {
        let (cursor, event) = self.events.iter().find(|(cursor, event)| {
            *cursor > self.download_cursor
                && matches!(event, Event::Download { state, .. } if state != "in_progress")
        })?;
        self.download_cursor = *cursor;
        Some(event.clone())
    }

    pub(super) fn cursor(&self) -> EventCursor {
        self.cursor
    }

    pub(super) fn since(&self, after: EventCursor) -> EventSlice {
        let mut retained: Vec<_> = self
            .events
            .iter()
            .chain(&self.requests)
            .filter(|(cursor, _)| *cursor > after)
            .collect();
        retained.sort_unstable_by_key(|(cursor, _)| *cursor);
        EventSlice {
            lost: self
                .cursor
                .saturating_sub(after)
                .saturating_sub(retained.len() as u64),
            cursor: self.cursor.max(after),
            events: retained
                .into_iter()
                .map(|(_, event)| event.clone())
                .collect(),
        }
    }

    pub(super) fn push(&mut self, event: Event, config: &EngineConfig) {
        let (ring, cap) = match event {
            Event::Request { .. } => (&mut self.requests, config.request_cap),
            _ => (&mut self.events, config.event_cap),
        };
        self.cursor += 1;
        ring.push_back((self.cursor, event));
        if ring.len() > cap {
            ring.pop_front();
        }
    }

    pub(super) fn publish_responses(&mut self, config: &EngineConfig) {
        let mut responses: Vec<_> = self
            .pending
            .iter_mut()
            .filter_map(|(key, request)| {
                let (received, status, bytes) = request.response?;
                request.published.is_none().then(|| {
                    (
                        received,
                        key,
                        request.event(&key.1, received, status, bytes),
                    )
                })
            })
            .collect();
        responses.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
        let responses: Vec<_> = responses
            .into_iter()
            .map(|(_, key, event)| (key.clone(), event))
            .collect();
        for (key, event) in responses {
            self.push(event, config);
            if let Some(request) = self.pending.get_mut(&key) {
                request.published = Some(self.cursor);
            }
        }
    }

    pub(super) fn absorb(&mut self, tab: &str, event: CdpEvent, config: &EngineConfig) {
        let params = &event.params;
        let item = match event.method.as_str() {
            "Target.targetCreated" => super::super::legacy::events::popup(&event)
                .filter(|(opener, _)| opener == tab)
                .map(|(_, item)| item),
            "Page.frameAttached" => {
                self.frames.insert(string(params, "frameId"));
                None
            }
            "Page.frameDetached" if params["reason"] == "remove" => {
                self.frames
                    .remove(params["frameId"].as_str().unwrap_or_default());
                None
            }
            "Browser.downloadWillBegin" | "Browser.downloadProgress" => {
                self.download(tab, &event, config.event_cap)
            }
            "Page.frameNavigated"
                if params.pointer("/frame/id").and_then(Value::as_str) == Some(tab) =>
            {
                params
                    .pointer("/frame/url")
                    .and_then(Value::as_str)
                    .map(navigated)
            }
            "Page.navigatedWithinDocument" if params["frameId"].as_str() == Some(tab) => {
                params["url"].as_str().map(navigated)
            }
            "Page.javascriptDialogOpening" => Some(Event::Dialog {
                kind: string(params, "type"),
                message: string(params, "message"),
                answer: params["answer"].clone(),
            }),
            "Runtime.consoleAPICalled" => Some(Event::Console {
                level: string(params, "type"),
                text: params["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(console_argument)
                    .collect::<Vec<_>>()
                    .join(" "),
            }),
            "Runtime.exceptionThrown" => {
                let info = &params["exceptionDetails"];
                Some(Event::Exception {
                    text: info
                        .pointer("/exception/description")
                        .and_then(Value::as_str)
                        .unwrap_or_else(|| info["text"].as_str().unwrap_or_default())
                        .to_owned(),
                    source: info["url"].as_str().map(redact_url),
                })
            }
            method if method.starts_with("Network.") => {
                self.network(event.session_id.unwrap_or_default(), method, params, config)
            }
            _ => None,
        };
        if let Some(item) = item {
            self.push(item, config);
        }
    }

    fn download(&mut self, tab: &str, event: &CdpEvent, cap: usize) -> Option<Event> {
        use crate::settle::download_events::{apply_event, now_ms};
        let guid = event.params["guid"].as_str()?;
        let frame = event.params["frameId"].as_str().unwrap_or_default();
        let before = self
            .downloads
            .iter()
            .find(|record| record.guid == guid)
            .cloned();
        if before.is_none() && frame != tab && !self.frames.contains(frame) {
            return None;
        }
        apply_event(&mut self.downloads, event, now_ms());
        let record = self.downloads.iter().find(|record| record.guid == guid)?;
        if before.as_ref() == Some(record) {
            return None;
        }
        let item = super::super::legacy::events::download_event(record);
        if self.downloads.len() > cap {
            self.downloads.remove(0);
        }
        Some(item)
    }

    fn network(
        &mut self,
        session: String,
        method: &str,
        params: &Value,
        config: &EngineConfig,
    ) -> Option<Event> {
        let key = (session, params["requestId"].as_str()?.to_owned());
        match method {
            "Network.requestWillBeSent" => {
                let tracked_since =
                    crate::settle::settle_tracker::tracked_request(params).then(Instant::now);
                if self.idle_since.is_some() && tracked_since.is_some() {
                    self.idle_activity = tracked_since;
                }
                let cap = config.request_cap;
                if self.pending.len() >= cap.saturating_mul(2).max(1)
                    && let Some(oldest) = self
                        .pending
                        .iter()
                        .min_by(|a, b| a.1.started.total_cmp(&b.1.started))
                        .map(|(key, _)| key.clone())
                {
                    self.pending.remove(&oldest);
                }
                let request = &params["request"];
                self.pending.insert(
                    key,
                    Request {
                        method: string(request, "method"),
                        url: redact_url(request["url"].as_str()?),
                        started: params["timestamp"].as_f64()?,
                        tracked_since,
                        response: None,
                        published: None,
                    },
                );
                None
            }
            "Network.responseReceived" => {
                self.pending.get_mut(&key)?.response = Some((
                    params["timestamp"].as_f64()?,
                    status(&params["response"]),
                    length(&params["response"]),
                ));
                None
            }
            "Network.loadingFinished" | "Network.loadingFailed" => {
                let record = self.pending.remove(&key)?;
                if record.tracked_since.is_some_and(|at| {
                    self.idle_since.is_some_and(|start| at >= start)
                        && at.elapsed()
                            < Duration::from_millis(u64::from(config.settle.network_cap_ms))
                }) {
                    self.idle_activity = Some(Instant::now());
                }
                let event = record.event(
                    &key.1,
                    params["timestamp"].as_f64()?,
                    record.response.and_then(|(_, status, _)| status),
                    length(params),
                );
                if let Some(cursor) = record.published {
                    if let Some((_, retained)) =
                        self.requests.iter_mut().find(|(seq, _)| *seq == cursor)
                    {
                        *retained = event;
                    }
                    None
                } else {
                    Some(event)
                }
            }
            _ => None,
        }
    }
}

fn navigated(url: &str) -> Event {
    Event::Navigated {
        url: redact_url(url),
    }
}

impl Request {
    fn event(&self, id: &str, end: f64, status: Option<u16>, bytes: u64) -> Event {
        Event::Request {
            id: id.to_owned(),
            method: self.method.clone(),
            url: self.url.clone(),
            status,
            bytes,
            ms: ((end - self.started) * 1000.0) as u32,
        }
    }
}

fn length(params: &Value) -> u64 {
    params["encodedDataLength"].as_f64().unwrap_or_default() as u64
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn status(response: &Value) -> Option<u16> {
    u16::try_from(response["status"].as_u64()?).ok()
}

fn console_argument(arg: &Value) -> String {
    match &arg["value"] {
        Value::String(value) => value.clone(),
        value if !value.is_null() => value.to_string(),
        _ => arg["unserializableValue"]
            .as_str()
            .or_else(|| arg["description"].as_str())
            .unwrap_or_else(|| arg["type"].as_str().unwrap_or_default())
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_rings_share_a_cursor_and_count_dropped_events() {
        let config = EngineConfig {
            event_cap: 1,
            request_cap: 1,
            ..EngineConfig::default()
        };
        let mut log = EventLog::default();
        let console = || Event::Console {
            level: "log".into(),
            text: "hello".into(),
        };
        let request = Event::Request {
            id: "r".into(),
            method: "GET".into(),
            url: "https://test.invalid/".into(),
            status: Some(200),
            bytes: 1,
            ms: 2,
        };
        log.push(console(), &config);
        log.push(request.clone(), &config);
        log.push(console(), &config);
        assert_eq!(
            log.since(0),
            EventSlice {
                events: vec![request, console()],
                cursor: 3,
                lost: 1
            }
        );
        assert_eq!(log.since(1).lost, 0);
        assert!(log.since(3).events.is_empty());
    }
}
