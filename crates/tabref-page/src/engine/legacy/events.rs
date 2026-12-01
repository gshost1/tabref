use std::collections::VecDeque;

use tabref_core::contract::{Event, EventCursor, EventSlice, TabId, redact_url};

use super::LegacyEngine;
use crate::{CdpEvent, DownloadRecord, DownloadState};

#[derive(Default)]
pub(super) struct TabEvents {
    head: EventCursor,
    events: VecDeque<Event>,
}

impl TabEvents {
    pub(super) fn since(&self, cursor: EventCursor) -> EventSlice {
        let count = self.head.saturating_sub(cursor);
        let keep = usize::try_from(count)
            .unwrap_or(usize::MAX)
            .min(self.events.len());
        EventSlice {
            events: self
                .events
                .iter()
                .skip(self.events.len() - keep)
                .cloned()
                .collect(),
            cursor: self.head.max(cursor),
            lost: 0,
        }
    }
}

impl LegacyEngine<'_> {
    pub(super) fn event_cursor(&self, tab: &TabId) -> EventCursor {
        self.events.get(tab).map_or(0, |log| log.head)
    }

    pub(super) fn record_event(&mut self, tab: &TabId, event: Event) {
        let log = self.events.entry(tab.clone()).or_default();
        log.head += 1;
        log.events.push_back(event);
        if log.events.len() > self.config.event_cap {
            log.events.pop_front();
        }
    }

    pub(super) fn capture_buffered_events(&mut self) {
        for event in self.connection.drain_events(|event| {
            matches!(
                event.method.as_str(),
                crate::DIALOG_OPENING | "Target.targetCreated" | "Target.targetInfoChanged"
            ) && (event.method == crate::DIALOG_OPENING
                || event.params.pointer("/targetInfo/openerId").is_some())
        }) {
            if event.method == crate::DIALOG_OPENING {
                let dialog = crate::dialog_json(&event);
                let tab = dialog["tab"].as_str().map(str::to_owned).or_else(|| {
                    self.sessions
                        .iter()
                        .find(|(_, page)| event.session_id.as_ref() == Some(&page.session_id))
                        .map(|(tab, _)| tab.clone())
                });
                if let Some(tab) = tab {
                    self.record_event(&tab, dialog_event(&dialog));
                }
            } else if let Some((opener, event)) = popup(&event) {
                self.record_event(&opener, event);
            }
        }
    }
}

fn popup(event: &CdpEvent) -> Option<(TabId, Event)> {
    let info = event.params.get("targetInfo")?;
    let field = |key| info.get(key).and_then(serde_json::Value::as_str);
    if event.method != "Target.targetCreated" || field("type")? != "page" {
        return None;
    }
    let opener = field("openerId")?.to_owned();
    Some((
        opener.clone(),
        Event::TabOpened {
            tab: field("targetId")?.to_owned(),
            url: redact_url(field("url").unwrap_or_default()),
            opener: Some(opener),
        },
    ))
}

pub(super) fn dialog_event(dialog: &serde_json::Value) -> Event {
    Event::Dialog {
        kind: dialog["type"].as_str().unwrap_or_default().to_owned(),
        message: dialog["message"].as_str().unwrap_or_default().to_owned(),
        answer: dialog["answer"].clone(),
    }
}

pub(super) fn download_event(record: &DownloadRecord) -> Event {
    Event::Download {
        id: record.guid.clone(),
        state: match record.state {
            DownloadState::InProgress => "in_progress",
            DownloadState::Completed => "completed",
            DownloadState::Canceled => "canceled",
            DownloadState::TooLarge { .. } => "too_large",
        }
        .to_owned(),
        path: record.path.clone(),
        bytes: record.bytes,
    }
}
