use std::collections::HashSet;

use tabref_core::contract::{Block, BlockKind, Change, Item, NodeId, PageModel};

use super::super::super::{RefBook, Rendered, ViewOptions, render_view};
use super::super::cursor::{append_order, document_order};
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
    finish_view(
        model,
        options,
        notes,
        render_view(model, None, options, refs),
    )
}

pub(crate) fn finish_view(
    model: &PageModel,
    options: &ViewOptions,
    notes: &[String],
    rendered: Rendered,
) -> RenderedUpdate {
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

pub(crate) fn full_view(
    model: &PageModel,
    reason: Option<FullReason>,
    refs: &mut RefBook,
) -> RenderedUpdate {
    let mut view = render_view_reply(model, &ViewOptions::default(), &[], refs);
    refs.remember_printed(model, &view.cursor.shown.ids, false);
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
    let order = document_order(model);
    let positions: std::collections::HashMap<_, _> =
        order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut covered = vec![false; order.len()];
    for region in &cut {
        covered[positions[&region.first]..=positions[&region.last]].fill(true);
    }
    let budget_hint = if options.all {
        "tabref see --find <text>"
    } else {
        "tabref see --all"
    };
    let mut run = None;
    for (id, covered) in order.into_iter().zip(covered) {
        if covered || printed.contains(&id) || id == model.body.id || id == model.dialogs.id {
            cut.extend(run.take());
        } else {
            let region = run.get_or_insert_with(|| CutRegion {
                first: id,
                last: id,
                command: budget_hint.into(),
            });
            region.last = id;
        }
    }
    cut.extend(run);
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
    let mut pending = None;
    for (index, row) in rows.into_iter().enumerate() {
        if printed.contains(&row.id) {
            cuts.extend(pending.take());
            row_cuts(row, printed, cuts);
        } else {
            let region = pending.get_or_insert_with(|| CutRegion {
                first: row.id,
                last: row.id,
                command: format!("tabref see --rows {}-", index + 1),
            });
            let mut order = Vec::new();
            append_order(row, &mut order);
            region.last = order.last().copied().unwrap_or(row.id);
        }
    }
    cuts.extend(pending);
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
