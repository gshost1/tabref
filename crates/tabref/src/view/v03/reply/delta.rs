use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use tabref_core::contract::{Change, ChangeSet, Coverage, Look, NodeId, PageModel, Since};

use super::super::RefBook;
use super::Cursor;

mod records;
#[cfg(test)]
mod tests;
mod view;

use records::{RecordContext, index, opens_modal};
use view::preview_refs;

pub(super) use view::full_view;
pub(crate) use view::{RenderedUpdate, finish_view, render_view_reply};

const MAX_LINES: usize = 12;
const MAX_CHARS: usize = 800;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FullReason {
    FirstLook,
    PageChanged,
    TooManyChanges,
}

impl FullReason {
    pub(crate) fn line(self) -> &'static str {
        match self {
            Self::FirstLook => "first look: full view",
            Self::PageChanged => "page changed: full view",
            Self::TooManyChanges => "too many changes: full view",
        }
    }
}

pub(crate) struct Delta<'a> {
    pub(crate) look: &'a Look,
    pub(crate) since: Option<&'a Since>,
    pub(crate) before: Option<&'a PageModel>,
    pub(crate) cursor: Option<&'a Cursor>,
    pub(crate) receipt_target: Option<NodeId>,
}

pub(crate) fn render_delta(delta: Delta<'_>, refs: &mut RefBook) -> RenderedUpdate {
    let model = &delta.look.model;
    let changes = delta.since.or(delta.look.since.as_ref());
    let reason = match changes {
        _ if delta.cursor.is_none() => Some(FullReason::FirstLook),
        Some(Since::Gone) => Some(FullReason::PageChanged),
        Some(Since::Changes(changes))
            if changes.navigated
                || delta
                    .cursor
                    .is_some_and(|cursor| changes.from != cursor.version)
                || changes.to != model.version =>
        {
            Some(FullReason::PageChanged)
        }
        Some(Since::Changes(changes)) if changes.overflow => Some(FullReason::TooManyChanges),
        Some(Since::Changes(_)) => None,
        None => Some(FullReason::FirstLook),
    };
    if let Some(reason) = reason {
        return full_view(model, Some(reason), refs);
    }
    let (Some(cursor), Some(Since::Changes(changes))) = (delta.cursor, changes) else {
        return full_view(model, Some(FullReason::FirstLook), refs);
    };
    let mut preview = preview_refs(refs, model, delta.before, &changes.records);
    let lines = records(&delta, changes, cursor, &mut preview);
    let mut shown = cursor.shown.clone();
    shown.ids.clear();
    let capped = cap(lines);
    let mut renumbered = HashMap::new();
    let mut numbers = refs.numbering();
    for line in &capped {
        let ids = line.ids.iter().chain(line.row_ids.iter().flatten());
        for &id in ids.clone() {
            if let Some(preview_number) = preview.number(&model.tab, id)
                && let Some(number) = numbers.number(id)
                && number != preview_number
            {
                renumbered.insert(preview_number, number);
            }
        }
        shown.ids.extend(ids.copied());
    }
    let mut text: Vec<_> = capped
        .into_iter()
        .map(|line| renumber_refs(&line.text, &renumbered))
        .collect();
    if !changes.churn.is_empty() {
        let count = changes.churn.len();
        let noun = if count == 1 { "place" } else { "places" };
        text.push(format!(
            "~ also changing on its own: {count} {noun} (not listed)"
        ));
    }
    numbers.finish();
    let ids = index(model);
    shown.ids.retain(|id| ids.contains_key(id));
    let mut seen = HashSet::new();
    shown.ids.retain(|id| seen.insert(*id));
    refs.remember_printed(model, &shown.ids);
    shown
        .cuts
        .retain(|cut| ids.contains_key(&cut.first) && ids.contains_key(&cut.last));
    RenderedUpdate {
        lines: text,
        cursor: Cursor {
            version: model.version,
            shown,
        },
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Text,
    Added,
    Removed,
    Changed,
    Moved,
}

impl Kind {
    fn of(record: &Change) -> Self {
        match record {
            Change::Text { .. } | Change::Title { .. } => Self::Text,
            Change::Added { .. } => Self::Added,
            Change::Removed { .. } => Self::Removed,
            Change::Moved { .. } => Self::Moved,
            _ => Self::Changed,
        }
    }
}

const KINDS: [(Kind, &str); 5] = [
    (Kind::Text, "text"),
    (Kind::Added, "added"),
    (Kind::Removed, "removed"),
    (Kind::Changed, "changed"),
    (Kind::Moved, "moved"),
];

struct Line {
    uncapped: bool,
    text: String,
    ids: Vec<NodeId>,
    row_ids: Vec<Vec<NodeId>>,
    counts: [usize; KINDS.len()],
}

impl Line {
    fn change(text: String, ids: Vec<NodeId>, count: usize, kind: Kind) -> Self {
        let mut counts = [0; KINDS.len()];
        counts[kind as usize] = count;
        Self {
            uncapped: false,
            text,
            ids,
            row_ids: vec![],
            counts,
        }
    }

    fn marker(text: String) -> Self {
        Self {
            uncapped: false,
            text,
            ids: vec![],
            row_ids: vec![],
            counts: [0; KINDS.len()],
        }
    }

    fn uncapped(text: String, ids: Vec<NodeId>) -> Self {
        Self {
            uncapped: true,
            ids,
            ..Self::marker(text)
        }
    }

    fn count(&self) -> usize {
        self.counts.iter().sum()
    }

    fn foldable(&self) -> bool {
        !self.uncapped && !self.text.contains('\n')
    }
}

fn records(
    delta: &Delta<'_>,
    changes: &ChangeSet,
    cursor: &Cursor,
    refs: &mut RefBook,
) -> Vec<Line> {
    let mut context = RecordContext::new(delta, changes, cursor, refs);
    let mut lines = Vec::new();
    let mut folded = HashMap::<String, usize>::new();
    let mut hidden_counts = [0; KINDS.len()];
    let mut hidden_hint: Option<(usize, String)> = None;
    let ordered = changes.records.iter().enumerate();
    for (position, record) in ordered
        .clone()
        .filter(|(_, record)| opens_modal(record))
        .chain(ordered.filter(|(_, record)| !opens_modal(record)))
    {
        if context.unchanged_label(record)
            || matches!(record, Change::Value { id, .. } | Change::States { id, .. } if Some(*id) == delta.receipt_target)
        {
            continue;
        }
        if !opens_modal(record)
            && let Some((region, command)) = context.cut_hint(position, record)
        {
            hidden_counts[context.kind(position, record) as usize] += 1;
            match hidden_hint {
                None => hidden_hint = Some((region, command.to_owned())),
                Some((first, _)) if first != region => {
                    hidden_hint = Some((first, "tabref see".to_owned()))
                }
                _ => {}
            }
            continue;
        }
        if let Some(line) = context.line(position, record) {
            if line.foldable()
                && let Some(&index) = folded.get(&line.text)
            {
                let previous: &mut Line = &mut lines[index];
                for (count, added) in previous.counts.iter_mut().zip(line.counts) {
                    *count += added;
                }
                previous.ids.extend(line.ids);
                previous.ids.extend(line.row_ids.into_iter().flatten());
            } else {
                if line.foldable() {
                    folded.insert(line.text.clone(), lines.len());
                }
                lines.push(line);
            }
        }
    }
    for line in &mut lines {
        let count = line.count();
        if count > 1 && line.counts[Kind::Moved as usize] != count {
            let _ = write!(line.text, " ×{count}");
        }
    }
    if let Some((_, hint)) = hidden_hint {
        let hidden: usize = hidden_counts.iter().sum();
        let noun = if hidden == 1 { "change" } else { "changes" };
        let mut marker = Line::marker(format!("… {hidden} {noun} in parts not shown: {hint}"));
        marker.counts = hidden_counts;
        lines.push(marker);
    }
    if lines.is_empty() && changes.churn.is_empty() {
        lines.push(Line::uncapped(no_change(&changes.coverage), vec![]));
    }
    lines
}

fn no_change(coverage: &Coverage) -> String {
    let mut line = "no visible page change".to_owned();
    let mut parts = Vec::new();
    match coverage.unread_frames {
        0 => {}
        1 => parts.push("1 frame from another site".to_owned()),
        count => parts.push(format!("{count} frames from other sites")),
    }
    match coverage.unchecked_elements {
        0 => {}
        1 => parts.push("1 element".to_owned()),
        count => parts.push(format!("{count} elements")),
    }
    if !parts.is_empty() {
        let _ = write!(line, "; not checked: {}", parts.join(", "));
    }
    line
}

fn renumber_refs(text: &str, renumbered: &HashMap<u32, u32>) -> String {
    if renumbered.is_empty() {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    let mut at = 0;
    while at + 2 < bytes.len() {
        let unescaped = at == 0 || bytes[at - 1] != b'\\';
        if unescaped && bytes[at] == b'[' && bytes[at + 1] == b'e' {
            let digits = at + 2;
            let mut end = digits;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > digits {
                if let Ok(preview) = text[digits..end].parse::<u32>()
                    && let Some(number) = renumbered.get(&preview)
                {
                    output.push_str(&text[copied..digits]);
                    output.push_str(&number.to_string());
                    copied = end;
                }
                at = end;
                continue;
            }
        }
        at += 1;
    }
    output.push_str(&text[copied..]);
    output
}

fn cap(lines: Vec<Line>) -> Vec<Line> {
    let mut rows = 0;
    let mut chars = 0;
    let mut result = Vec::new();
    let mut omitted = [0; KINDS.len()];
    let mut capped = false;
    for mut line in lines {
        if line.uncapped {
            result.push(line);
            continue;
        }
        let mut kept = 0;
        let mut bytes = 0;
        for row in line.text.lines() {
            let cost = row.chars().count() + 1;
            if capped || rows == MAX_LINES || chars + cost > MAX_CHARS {
                capped = true;
                break;
            }
            rows += 1;
            chars += cost;
            bytes += row.len() + 1;
            kept += 1;
        }
        let lone_header = capped
            && kept == 1
            && line.row_ids.len() > 1
            && line.row_ids.first().is_some_and(|ids| ids.len() == 1);
        if capped {
            for (count, added) in omitted.iter_mut().zip(line.counts) {
                *count += added;
            }
            if kept > 0 {
                line.text.truncate(bytes - 1);
                line.row_ids.truncate(kept);
            }
        }
        if kept > 0 && !lone_header {
            result.push(line);
        }
    }
    if let Some(summary) = summary(omitted) {
        result.push(Line::marker(summary));
    }
    result
}

fn summary(counts: [usize; KINDS.len()]) -> Option<String> {
    let count: usize = counts.iter().sum();
    if count == 0 {
        return None;
    }
    let parts: Vec<_> = KINDS
        .into_iter()
        .filter_map(|(kind, name)| {
            let total = counts[kind as usize];
            (total > 0).then(|| format!("{total} {name}"))
        })
        .collect();
    let noun = if count == 1 { "change" } else { "changes" };
    let counts = if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    };
    Some(format!("… {count} more {noun}{counts}: tabref see"))
}
