use std::collections::HashSet;

use tabref_core::contract::{Block, BlockKind, Change, Item, NodeId, PageModel};

use super::super::super::{RefBook, ViewOptions, render_view};
use super::super::{Cursor, CutRegion, Shown, notes_line};
use super::{FullReason, index};

pub(crate) struct RenderedUpdate {
    pub(crate) lines: Vec<String>,
    pub(crate) cursor: Cursor,
}

pub(crate) fn render_view_reply(
    model: &PageModel,
    options: &ViewOptions,
    notes: &[String],
    refs: &mut RefBook,
) -> RenderedUpdate {
    let rendered = render_view(model, None, options, refs);
    let mut text = rendered.text.lines();
    let mut lines = Vec::new();
    lines.extend(text.next().map(str::to_owned));
    lines.extend(notes_line(notes));
    lines.extend(text.map(str::to_owned));
    let cuts = cut_regions(model, &rendered.printed, options);
    RenderedUpdate {
        lines,
        cursor: Cursor {
            version: model.version,
            shown: Shown {
                ids: rendered.printed,
                cuts,
            },
        },
    }
}

pub(super) fn full_view(
    model: &PageModel,
    notes: &[String],
    reason: Option<FullReason>,
    refs: &mut RefBook,
) -> RenderedUpdate {
    let mut view = render_view_reply(model, &ViewOptions::default(), notes, refs);
    if let Some(reason) = reason {
        view.lines.insert(0, reason.line().to_owned());
    }
    view
}

pub(super) fn preview_refs(
    refs: &mut RefBook,
    model: &PageModel,
    before: Option<&PageModel>,
    records: &[Change],
) -> RefBook {
    refs.select_tab(&model.tab);
    let next = refs.numbering().mark();
    let current = index(model);
    let old = before.map(index).unwrap_or_default();
    let known = current
        .keys()
        .chain(old.keys())
        .copied()
        .chain(records.iter().filter_map(|record| match record {
            Change::Removed { id, .. } => Some(*id),
            _ => None,
        }))
        .filter_map(|id| refs.number(&model.tab, id).map(|number| (id, number)))
        .collect();
    RefBook::memory(&model.tab, next, [(model.tab.clone(), known)].into())
}

fn cut_regions(model: &PageModel, ids: &[NodeId], options: &ViewOptions) -> Vec<CutRegion> {
    let printed: HashSet<_> = ids.iter().copied().collect();
    let mut cut = Vec::new();
    for block in [&model.dialogs, &model.body] {
        row_cuts(block, &printed, &mut cut);
    }
    let known: HashSet<_> = cut
        .iter()
        .flat_map(|region| region.ids.iter().copied())
        .collect();
    let mut omitted = Vec::new();
    collect_missing(&model.dialogs, &printed, &known, &mut omitted);
    collect_missing(&model.body, &printed, &known, &mut omitted);
    if !omitted.is_empty() {
        cut.push(CutRegion {
            ids: omitted,
            command: if options.all {
                "tabref see --find <text>"
            } else {
                "tabref see --all"
            }
            .into(),
        });
    }
    cut
}

fn row_cuts(block: &Block, printed: &HashSet<NodeId>, cuts: &mut Vec<CutRegion>) {
    if !matches!(block.kind, BlockKind::List | BlockKind::Table) || !printed.contains(&block.id) {
        for item in &block.items {
            if let Item::Block(child) = item {
                row_cuts(child, printed, cuts);
            }
        }
        return;
    }
    let mut rows = Vec::new();
    items(block, &mut rows);
    let mut pending = Vec::new();
    let mut first = 0;
    for (index, row) in rows.into_iter().enumerate() {
        if printed.contains(&row.id) {
            append_cut(cuts, &mut pending, first);
            row_cuts(row, printed, cuts);
        } else {
            if pending.is_empty() {
                first = index + 1;
            }
            collect_missing(row, printed, &HashSet::new(), &mut pending);
            pending.push(row.id);
        }
    }
    append_cut(cuts, &mut pending, first);
}

fn items<'a>(block: &'a Block, rows: &mut Vec<&'a Block>) {
    for item in &block.items {
        let Item::Block(child) = item else { continue };
        match child.kind {
            BlockKind::ListItem => rows.push(child),
            BlockKind::Row
                if !child.items.iter().all(
                    |cell| matches!(cell, Item::Block(cell) if cell.kind == BlockKind::HeaderCell),
                ) =>
            {
                rows.push(child)
            }
            BlockKind::Generic => items(child, rows),
            _ => {}
        }
    }
}

fn append_cut(cuts: &mut Vec<CutRegion>, pending: &mut Vec<NodeId>, first: usize) {
    if !pending.is_empty() {
        cuts.push(CutRegion {
            ids: std::mem::take(pending),
            command: format!("tabref see --rows {first}-"),
        });
    }
}

fn collect_missing(
    block: &Block,
    printed: &HashSet<NodeId>,
    known: &HashSet<NodeId>,
    omitted: &mut Vec<NodeId>,
) {
    for item in &block.items {
        let id = item.id();
        if !printed.contains(&id) && !known.contains(&id) && !matches!(item, Item::Break { .. }) {
            omitted.push(id);
        }
        if let Item::Block(child) = item {
            collect_missing(child, printed, known, omitted);
        }
    }
}
