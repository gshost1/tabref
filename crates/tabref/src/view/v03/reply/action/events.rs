use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use tabref_core::contract::Event;
use tabref_page::cut_chars;

use super::super::super::tokens::{escape_brackets, quote_label};
use super::plain;

const EVENT_LINES: usize = 5;
const PAGE_ERROR_LINES: usize = 3;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct DownloadDisplay {
    pub(crate) filename: String,
    pub(crate) cancel_reason: Option<String>,
    pub(crate) legacy_line: Option<String>,
}

enum EventLine {
    Event(String, usize),
    Overflow(&'static str, usize),
}

impl EventLine {
    fn count(&self) -> usize {
        match self {
            Self::Event(_, count) | Self::Overflow(_, count) => *count,
        }
    }

    fn render(self) -> String {
        match self {
            Self::Event(line, 1) => line,
            Self::Event(line, count) => format!("{line} ×{count}"),
            Self::Overflow(kind, count) => {
                let noun = if count == 1 { "error" } else { "errors" };
                format!("… {count} more {kind} {noun}")
            }
        }
    }
}

#[derive(Default)]
struct ErrorCap {
    seen: usize,
    marker: Option<usize>,
}

impl ErrorCap {
    fn show(&mut self, kind: &'static str, lines: &mut Vec<EventLine>) -> bool {
        self.seen += 1;
        if self.seen <= PAGE_ERROR_LINES {
            return true;
        }
        if let Some(index) = self.marker {
            if let EventLine::Overflow(_, count) = &mut lines[index] {
                *count += 1;
            }
        } else {
            self.marker = Some(lines.len());
            lines.push(EventLine::Overflow(kind, 1));
        }
        false
    }
}

pub(super) fn events(
    events: &[Event],
    downloads: &BTreeMap<String, DownloadDisplay>,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut dialogs = HashMap::<String, usize>::new();
    let mut page_errors = ErrorCap::default();
    let mut console_errors = ErrorCap::default();
    for event in events {
        let line = match event {
            Event::Dialog {
                kind,
                message,
                answer,
            } => {
                let kind = plain(kind);
                let answer = match answer {
                    serde_json::Value::String(answer)
                        if matches!(answer.as_str(), "accepted" | "dismissed") =>
                    {
                        plain(answer)
                    }
                    serde_json::Value::String(answer) => {
                        format!("answered {}", quote_label(answer).text)
                    }
                    serde_json::Value::Bool(true) => "accepted".to_owned(),
                    serde_json::Value::Bool(false) => "dismissed".to_owned(),
                    _ => continue,
                };
                let line = format!("dialog {kind} {} {answer}", quote_label(message).text);
                if let Some(&index) = dialogs.get(&line) {
                    if let EventLine::Event(_, count) = &mut lines[index] {
                        *count += 1;
                    }
                } else {
                    dialogs.insert(line.clone(), lines.len());
                    lines.push(EventLine::Event(line, 1));
                }
                continue;
            }
            Event::Download {
                id,
                state,
                path,
                bytes,
            } => {
                let Some(display) = downloads.get(id) else {
                    continue;
                };
                let name = page_text(&display.filename);
                match (state.as_str(), path, display.cancel_reason.as_deref()) {
                    ("completed", Some(path), _) => format!(
                        "download {name} {} saved: {}",
                        bytes_text(*bytes),
                        page_text(path)
                    ),
                    ("canceled" | "cancelled", _, Some(reason)) => {
                        format!("download {name} canceled ({})", page_text(reason))
                    }
                    _ => match &display.legacy_line {
                        Some(line) => page_text(line),
                        None => continue,
                    },
                }
            }
            Event::Exception { text, source } => {
                if !page_errors.show("page", &mut lines) {
                    continue;
                }
                let source = source
                    .as_ref()
                    .map(|source| format!(" ({source})"))
                    .unwrap_or_default();
                escape_brackets(&plain(&cut_chars(
                    &format!("page error: {text}{source}"),
                    160,
                )))
            }
            Event::Console { level, text } if level == "error" => {
                if !console_errors.show("console", &mut lines) {
                    continue;
                }
                escape_brackets(&plain(&cut_chars(&format!("console error: {text}"), 160)))
            }
            Event::Request { .. }
            | Event::Console { .. }
            | Event::TabOpened { .. }
            | Event::Navigated { .. } => continue,
        };
        lines.push(EventLine::Event(line, 1));
    }
    let more: usize = lines.iter().skip(EVENT_LINES).map(EventLine::count).sum();
    let mut result: Vec<_> = lines
        .into_iter()
        .take(EVENT_LINES)
        .map(EventLine::render)
        .collect();
    if more != 0 {
        let noun = if more == 1 { "event" } else { "events" };
        result.push(format!("… {more} more {noun}"));
    }
    result
}

fn page_text(text: &str) -> String {
    escape_brackets(&plain(text))
}

fn bytes_text(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.1} KB", bytes as f64 / 1_000.0)
    } else {
        let noun = if bytes == 1 { "byte" } else { "bytes" };
        format!("{bytes} {noun}")
    }
}
