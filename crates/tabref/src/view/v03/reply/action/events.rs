use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use tabref_core::contract::Event;
use tabref_page::cut_chars;

use super::super::super::tokens::quote;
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
    let mut errors = 0;
    let mut more_errors = 0;
    let mut error_pos = None;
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
                    serde_json::Value::String(answer) => format!("answered {}", quote(answer)),
                    serde_json::Value::Bool(true) => "accepted".to_owned(),
                    serde_json::Value::Bool(false) => "dismissed".to_owned(),
                    _ => continue,
                };
                let line = format!("dialog {kind} {} {answer}", quote(message));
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
                errors += 1;
                if errors > PAGE_ERROR_LINES {
                    error_pos.get_or_insert(lines.len());
                    more_errors += 1;
                    continue;
                }
                let source = source
                    .as_ref()
                    .map(|source| format!(" ({})", plain(source)))
                    .unwrap_or_default();
                cut_chars(&format!("page error: {}{source}", plain(text)), 160)
            }
            Event::Console { level, text } if level == "error" => {
                errors += 1;
                if errors > PAGE_ERROR_LINES {
                    error_pos.get_or_insert(lines.len());
                    more_errors += 1;
                    continue;
                }
                cut_chars(&format!("console error: {}", plain(text)), 160)
            }
            Event::Request { .. }
            | Event::Console { .. }
            | Event::TabOpened { .. }
            | Event::Navigated { .. } => continue,
        };
        lines.push((line, 1));
    }
    if let Some(position) = error_pos {
        let noun = if more_errors == 1 { "error" } else { "errors" };
        lines.insert(position, (format!("… {more_errors} more page {noun}"), 1));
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
