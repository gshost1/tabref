use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;
use tabref_core::contract::{Block, BlockKind, Item, NodeId, PageModel, Refusal, RefusalCode};
use tabref_core::{AppError, ErrorCode};

use super::RefBook;
use super::body::{Layout, Node, find, main_block, quantity};
use super::escaped::Escaped;
use super::lines::{Line, Output, WindowKind};
use super::metadata::{FIND_HINT, frames_line, header, size, truncation_line};
use super::ref_book::Numbering;
use super::tokens::ControlOptions;

#[cfg(test)]
#[path = "text_tests.rs"]
mod text_tests;

const VIEW_BUDGET: usize = 12_000;
const ALL_BUDGET: usize = 80_000;
const MAIN_BUDGET: usize = 24_000;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ViewOptions {
    pub(crate) all: bool,
    pub(crate) full: bool,
    pub(crate) rows: Option<RowWindow>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub(crate) struct RowWindow {
    pub(crate) first: usize,
    pub(crate) last: Option<usize>,
}

pub(crate) struct Rendered {
    pub(crate) text: String,
    pub(crate) printed: Vec<NodeId>,
}

pub(crate) fn render_view(
    model: &PageModel,
    root: Option<NodeId>,
    opts: &ViewOptions,
    refs: &mut RefBook,
) -> Rendered {
    render(model, root, opts, refs, false)
}

pub(crate) fn render_main(
    model: &PageModel,
    root: Option<NodeId>,
    opts: &ViewOptions,
    refs: &mut RefBook,
) -> Rendered {
    render(model, root, opts, refs, true)
}

pub(crate) fn section_root(model: &PageModel, label: &str) -> Result<NodeId, AppError> {
    fn labelled(block: &Block, label: &str, matches: &mut Vec<NodeId>) {
        if block.label.as_deref() == Some(label) {
            matches.push(block.id);
        }
        for item in &block.items {
            if let Item::Block(child) = item {
                labelled(child, label, matches);
            }
        }
    }
    let mut matches = Vec::new();
    labelled(&model.body, label, &mut matches);
    labelled(&model.dialogs, label, &mut matches);
    let label = super::tokens::quote_label(label).text;
    let (code, kind, message) = match matches.as_slice() {
        [root] => return Ok(*root),
        [] => (
            "locate_not_found",
            ErrorCode::ElementNotFound,
            format!("no block is labelled {label}"),
        ),
        many => (
            "locate_ambiguous",
            ErrorCode::AmbiguousTarget,
            format!("{} blocks are labelled {label}", many.len()),
        ),
    };
    Err(AppError::new(kind, message)
        .with_details(serde_json::json!({"kind": code, "candidates": matches})))
}

pub(crate) fn named_section(model: &mut PageModel, label: &str) -> Option<Result<NodeId, Refusal>> {
    match section_root(model, label) {
        Ok(root) => Some(Ok(root)),
        Err(error) if error.kind() == Some("locate_not_found") => {
            heading_root(model, label).map(Ok)
        }
        Err(error) => {
            let candidates = error
                .details
                .as_ref()
                .and_then(|details| details["candidates"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|id| id.as_u64().map(NodeId))
                .collect::<Vec<_>>();
            let entries = candidates
                .iter()
                .filter_map(|id| {
                    let Node::Block(block) =
                        find(&model.body, *id).or_else(|| find(&model.dialogs, *id))?
                    else {
                        return None;
                    };
                    Some(json!({ "id": id, "kind": block.kind, "label": label }))
                })
                .collect::<Vec<_>>();
            Some(Err(Refusal {
                code: RefusalCode::LocateAmbiguous,
                details: json!({
                    "kind": "block", "query": label, "count": candidates.len(), "candidates": entries,
                }),
                candidates,
                legacy: Some(error),
            }))
        }
    }
}

pub(crate) fn heading_root(model: &mut PageModel, label: &str) -> Option<NodeId> {
    let items =
        heading_range(&model.body, label).or_else(|| heading_range(&model.dialogs, label))?;
    model.body.items = items.to_vec();
    Some(model.body.id)
}

fn heading_range<'a>(block: &'a Block, label: &str) -> Option<&'a [Item]> {
    for (index, item) in block.items.iter().enumerate() {
        let Item::Block(child) = item else { continue };
        if let BlockKind::Heading(level) = child.kind {
            let text = child
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Text { text, .. } => Some(text.as_str()),
                    Item::Control(control) => Some(control.name.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            if child.label.as_deref() == Some(label) || tabref_page::squash(&text) == label {
                let tail = &block.items[index + 1..];
                let count = tail.iter().take_while(|item| !matches!(item, Item::Block(block) if matches!(block.kind, BlockKind::Heading(next) if next <= level))).count();
                return Some(&block.items[index..=index + count]);
            }
        }
        if let Some(range) = heading_range(child, label) {
            return Some(range);
        }
    }
    None
}

fn render(
    model: &PageModel,
    root: Option<NodeId>,
    opts: &ViewOptions,
    refs: &mut RefBook,
    main: bool,
) -> Rendered {
    refs.select_tab(&model.tab);
    let mut layout = Layout::new(opts);
    if let Some(root) = root {
        if let Some(node) = find(&model.dialogs, root).or_else(|| find(&model.body, root)) {
            layout.node(node, 0);
        }
    } else if main {
        layout.children(main_block(&model.body), 0);
    } else {
        layout.children(&model.dialogs, 0);
        if model.body.kind == BlockKind::Generic && model.body.label.is_none() {
            layout.children(&model.body, 0);
        } else {
            layout.node(Node::Block(&model.body), 0);
        }
    }

    let budget = if opts.all {
        ALL_BUDGET
    } else if main {
        MAIN_BUDGET
    } else {
        VIEW_BUDGET
    };
    let mut numbers = refs.numbering();
    let budget_hint = if opts.all {
        FIND_HINT
    } else {
        "tabref see --all"
    };
    let site = RenderSite {
        url: &model.url,
        options: ControlOptions::for_view(opts.full),
    };
    let body = fit(&layout.lines, &mut numbers, &site, budget, budget_hint);
    numbers.finish();
    let mut output = vec![header(model)];
    let mut printed = Vec::new();
    let mut seen = HashSet::new();
    let (line_count, chars) = (body.lines.len(), body.lines.iter().map(Output::cost).sum());
    for line in body.lines {
        printed.extend(line.printed().filter(|id| seen.insert(*id)));
        output.push(line.text);
    }
    if root.is_none()
        && let Some(line) = frames_line(&model.frames)
    {
        output.push(line);
    }
    if root.is_none()
        && let Some(line) = model.truncated.as_ref().and_then(truncation_line)
    {
        output.push(line);
    }
    let size = size(line_count, chars);
    let mut cuts = Vec::new();
    let mut more = body.hints;
    if body.rows > 0 {
        cuts.push(quantity(body.rows, "row"));
    }
    if body.items > 0 {
        cuts.push(quantity(body.items, "item"));
    }
    let budget_cut = body.budget_cut + body.clipped;
    let line_cut = budget_cut + body.code_cut;
    if line_cut > 0 {
        cuts.push(quantity(line_cut, "line"));
    }
    if budget_cut > 0 && !opts.all {
        more.push(budget_hint.to_owned());
    }
    if body.paragraph_cut > 0 {
        cuts.push(quantity(body.paragraph_cut, "paragraph"));
    }
    if body.code_cut > 0 || body.paragraph_cut > 0 {
        more.push("tabref see --full".to_owned());
    }
    let footer = if cuts.is_empty() {
        format!("-- {size}, all shown")
    } else {
        if budget_cut > 0 || body.rows > 0 || body.items > 0 {
            more.push(FIND_HINT.to_owned());
        }
        format!(
            "-- {size}; cut: {}; more: {}",
            cuts.join(", "),
            more.join(" | ")
        )
    };
    output.push(footer);
    let mut text = output.join("\n");
    text.push('\n');
    Rendered { text, printed }
}

#[derive(Default)]
pub(super) struct Fitted {
    pub(super) lines: Vec<Output>,
    rows: usize,
    items: usize,
    hints: Vec<String>,
    budget_cut: usize,
    clipped: usize,
    code_cut: usize,
    paragraph_cut: usize,
}

pub(super) struct RenderSite<'a> {
    pub(super) url: &'a str,
    pub(super) options: ControlOptions,
}

pub(super) fn fit(
    lines: &[Line<'_>],
    numbers: &mut Numbering<'_>,
    site: &RenderSite<'_>,
    budget: usize,
    budget_hint: &str,
) -> Fitted {
    let start = numbers.mark();
    let mut size = 0;
    let mut reserve = 0;
    let mut last_ref = None;
    for (index, line) in lines.iter().enumerate() {
        render_line(line, numbers, site, last_ref, |output, _| {
            if let Some(reference) = output.last_ref() {
                last_ref = Some((index, reference));
            }
            let cost = output.budget_cost();
            size += cost;
            if line.keep {
                reserve += cost;
            }
            output.after
        });
    }
    numbers.rewind(start);
    last_ref = None;
    let room = if size > budget { budget - 500 } else { budget };
    let mut reserve = reserve.min(room / 2);
    let mut fitted = Fitted::default();
    let mut spent = 0;
    let mut cut_at = None;
    for (index, line) in lines.iter().enumerate() {
        let mut complete = true;
        render_line(line, numbers, site, last_ref, |mut output, before| {
            let cost = output.budget_cost();
            if cost > budget {
                output.clip(budget - 1, before);
                fitted.clipped += 1;
                complete = false;
            } else if !((cut_at.is_none()
                && spent + cost + if line.keep { 0 } else { reserve } <= room)
                || (line.keep && cost <= reserve && spent + cost <= room))
            {
                cut_at.get_or_insert(fitted.lines.len());
                fitted.budget_cut += 1;
                complete = false;
                return before;
            }
            if line.keep {
                reserve = reserve.saturating_sub(cost);
            }
            spent += output.budget_cost();
            if let Some(reference) = output.last_ref() {
                last_ref = Some((index, reference));
            }
            let after = output.after;
            fitted.lines.push(output);
            after
        });
        if complete {
            fitted.code_cut += line.code_cut;
            fitted.paragraph_cut += line.paragraph_cut;
            if let Some(window) = &line.window {
                match window.kind {
                    WindowKind::Items => fitted.items += window.count,
                    WindowKind::Rows => fitted.rows += window.count,
                }
                if !fitted.hints.contains(&window.hint) {
                    fitted.hints.push(window.hint.clone());
                }
            }
        }
    }
    if let Some(cut_at) = cut_at {
        fitted.lines.insert(
            cut_at,
            Output::plain(
                0,
                format!(
                    "… {}: {budget_hint}",
                    quantity(fitted.budget_cut, "more line")
                ),
                numbers.mark(),
            ),
        );
    }
    fitted
}

fn render_line(
    line: &Line<'_>,
    numbers: &mut Numbering<'_>,
    site: &RenderSite<'_>,
    last_ref: Option<(usize, u32)>,
    mut emit: impl FnMut(Output, u32) -> u32,
) {
    let Some(unloaded) = &line.unloaded else {
        line.render(numbers, site.url, site.options, emit);
        return;
    };
    let noun = unloaded.kind.noun();
    let plural = if unloaded.count == 1 { "" } else { "s" };
    let mut text = Escaped::from(format!("… {} more {noun}{plural} below", unloaded.count));
    if let Some(label) = &unloaded.label {
        text.push_str(": tabref do scroll down in ");
        text.push_quoted(label, false);
    } else if let Some((index, reference)) = last_ref
        && index >= unloaded.start
    {
        text.push_str(&format!(": tabref do scroll down e{reference}"));
    }
    let mark = numbers.mark();
    emit(Output::plain(line.depth, text, mark), mark);
}
