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

const MAX_LINES: usize = 30;
const MAX_CHARS: usize = 2_000;
const MAX_VIEW_PERCENT: usize = 60;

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
    let did_change = lines.iter().any(|line| line.count() > 0);
    if did_change && !lines.iter().any(|line| line.modal) {
        let mut preview = preview_refs(refs, model, delta.before, &changes.records);
        let rendered = full_view(model, None, &mut preview);
        let view_chars: usize = rendered
            .lines
            .iter()
            .map(|line| line.chars().count() + 1)
            .sum();
        let delta_chars: usize = lines.iter().map(Line::chars).sum();
        if delta_chars.saturating_mul(100) >= view_chars.saturating_mul(MAX_VIEW_PERCENT) {
            return full_view(model, Some(FullReason::TooManyChanges), refs);
        }
    }
    let mut shown = cursor.shown.clone();
    shown.ids.clear();
    let mut text = Vec::new();
    let mut numbers = refs.numbering();
    for line in cap(&lines) {
        for &id in &line.ids {
            if preview.number(&model.tab, id).is_some() {
                numbers.number(id);
            }
        }
        shown.ids.extend(line.ids.iter().copied());
        text.push(line.text);
    }
    numbers.finish();
    let ids = index(model);
    shown.ids.retain(|id| ids.contains_key(id));
    let mut seen = HashSet::new();
    shown.ids.retain(|id| seen.insert(*id));
    refs.remember_printed(model, &shown.ids, false);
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
    modal: bool,
    text: String,
    ids: Vec<NodeId>,
    counts: [usize; KINDS.len()],
    rows: usize,
}

impl Line {
    fn change(text: String, ids: Vec<NodeId>, count: usize, kind: Kind) -> Self {
        let mut counts = [0; KINDS.len()];
        counts[kind as usize] = count;
        Self {
            modal: false,
            rows: text.lines().count(),
            text,
            ids,
            counts,
        }
    }

    fn marker(text: String) -> Self {
        Self {
            modal: false,
            rows: 1,
            text,
            ids: vec![],
            counts: [0; KINDS.len()],
        }
    }

    fn chars(&self) -> usize {
        self.text.chars().count() + 1
    }

    fn count(&self) -> usize {
        self.counts.iter().sum()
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
            if !line.modal
                && line.rows == 1
                && let Some(&index) = folded.get(&line.text)
            {
                let previous: &mut Line = &mut lines[index];
                for (count, added) in previous.counts.iter_mut().zip(line.counts) {
                    *count += added;
                }
                previous.ids.extend(line.ids);
            } else {
                if !line.modal && line.rows == 1 {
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
    if !changes.churn.is_empty() {
        let count = changes.churn.len();
        let noun = if count == 1 { "place" } else { "places" };
        lines.push(Line::marker(format!(
            "~ also changing on its own: {count} {noun} (not listed)"
        )));
    }
    if lines.is_empty() {
        lines.push(Line::marker(no_change(&changes.coverage)));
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
    match coverage.unchecked_blocks {
        0 => {}
        1 => parts.push("1 block too large to check".to_owned()),
        count => parts.push(format!("{count} blocks too large to check")),
    }
    if !parts.is_empty() {
        let _ = write!(line, "; not checked: {}", parts.join(", "));
    }
    line
}

fn cap(lines: &[Line]) -> Vec<Line> {
    let mut rows = 0;
    let mut chars = 0;
    let mut result = Vec::new();
    for (position, line) in lines.iter().enumerate() {
        if !line.modal {
            rows += line.rows;
            chars += line.chars();
        }
        if rows > MAX_LINES || chars > MAX_CHARS {
            if let Some(summary) = summary(&lines[position..]) {
                result.push(Line::marker(summary));
            }
            break;
        }
        result.push(Line {
            modal: line.modal,
            text: line.text.clone(),
            ids: line.ids.clone(),
            counts: line.counts,
            rows: line.rows,
        });
    }
    result
}

fn summary(lines: &[Line]) -> Option<String> {
    let count: usize = lines.iter().map(Line::count).sum();
    if count == 0 {
        return None;
    }
    let parts: Vec<_> = KINDS
        .into_iter()
        .filter_map(|(kind, name)| {
            let total: usize = lines.iter().map(|line| line.counts[kind as usize]).sum();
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
