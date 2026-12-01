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

pub(super) fn events(
    events: &[Event],
    downloads: &BTreeMap<String, DownloadDisplay>,
) -> Vec<String> {
    let mut lines: Vec<(String, usize)> = Vec::new();
    let mut dialogs = HashMap::<String, usize>::new();
    let mut errors = [0, 0];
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
                        format!("answered {}", quote_label(answer))
                    }
                    serde_json::Value::Bool(true) => "accepted".to_owned(),
                    serde_json::Value::Bool(false) => "dismissed".to_owned(),
                    _ => continue,
                };
                let line = format!("dialog {kind} {} {answer}", quote_label(message));
                if let Some(&index) = dialogs.get(&line) {
                    lines[index].1 += 1;
                } else {
                    dialogs.insert(line.clone(), lines.len());
                    lines.push((line, 1));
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
                let name = plain(&display.filename);
                match (state.as_str(), path, display.cancel_reason.as_deref()) {
                    ("completed", Some(path), _) => format!(
                        "download {name} {} saved: {}",
                        bytes_text(*bytes),
                        plain(path)
                    ),
                    ("canceled" | "cancelled", _, Some(reason)) => {
                        format!("download {name} canceled ({})", plain(reason))
                    }
                    _ => match &display.legacy_line {
                        Some(line) => plain(line),
                        None => continue,
                    },
                }
            }
            Event::Exception { text, source } => {
                errors[0] += 1;
                if errors[0] > PAGE_ERROR_LINES {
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
                errors[1] += 1;
                if errors[1] > PAGE_ERROR_LINES {
                    continue;
                }
                escape_brackets(&plain(&cut_chars(&format!("console error: {text}"), 160)))
            }
            Event::Request { .. }
            | Event::Console { .. }
            | Event::TabOpened { .. }
            | Event::Navigated { .. } => continue,
        };
        lines.push((line, 1));
    }
    let more: usize = lines
        .iter()
        .skip(EVENT_LINES)
        .map(|(_, count)| *count)
        .sum();
    let mut result: Vec<_> = lines
        .into_iter()
        .take(EVENT_LINES)
        .map(|(line, count)| {
            if count == 1 {
                line
            } else {
                format!("{line} ×{count}")
            }
        })
        .collect();
    if more != 0 {
        let noun = if more == 1 { "event" } else { "events" };
        result.push(format!("… {more} more {noun}"));
    }
    for (index, kind) in ["page", "console"].into_iter().enumerate() {
        let extra = errors[index].saturating_sub(PAGE_ERROR_LINES);
        if extra != 0 {
            let noun = if extra == 1 { "error" } else { "errors" };
            result.push(format!("… {extra} more {kind} {noun}"));
        }
    }
    result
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
