use std::collections::HashSet;

use serde::Deserialize;
use tabref_core::contract::{BlockKind, NodeId, PageModel};

use super::RefBook;
use super::body::{Layout, Node, find, main_block, quantity};
use super::lines::{Line, Output, WindowKind};
use super::metadata::{FIND_HINT, frames_line, header, size, truncation_line};
use super::ref_book::Numbering;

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
    let body = fit(&layout.lines, &mut numbers, &model.url, budget);
    numbers.finish();
    let mut output = vec![header(model)];
    let mut printed = Vec::new();
    let mut seen = HashSet::new();
    let (line_count, chars) = (body.lines.len(), body.lines.iter().map(Output::cost).sum());
    for line in body.lines {
        printed.extend(line.ids.into_iter().filter(|id| seen.insert(*id)));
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
    if body.budget_cut > 0 {
        cuts.push(quantity(body.budget_cut, "line"));
        more.push("tabref see --all".to_owned());
    }
    if body.shortened > 0 {
        cuts.push(quantity(body.shortened, "paragraph"));
        more.push("tabref see --full".to_owned());
    }
    let footer = if cuts.is_empty() {
        format!("-- {size}, all shown")
    } else {
        more.push(FIND_HINT.to_owned());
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
struct Fitted {
    lines: Vec<Output>,
    rows: usize,
    items: usize,
    hints: Vec<String>,
    budget_cut: usize,
    shortened: usize,
}

fn fit(lines: &[Line<'_>], numbers: &mut Numbering<'_>, url: &str, budget: usize) -> Fitted {
    let start = numbers.mark();
    let mut size = 0;
    let mut reserve = 0;
    for line in lines {
        let cost = line
            .render(numbers, url)
            .iter()
            .map(Output::cost)
            .sum::<usize>();
        size += cost;
        if line.keep {
            reserve += cost;
        }
    }
    numbers.rewind(start);
    let room = if size > budget { budget - 500 } else { budget };
    let mut reserve = reserve.min(room / 2);
    let mut fitted = Fitted::default();
    let mut spent = 0;
    let mut cut_at = None;
    for line in lines {
        let mut mark = numbers.mark();
        let rendered = line.render(numbers, url);
        let mut complete = true;
        for output in rendered {
            let cost = output.cost();
            if (cut_at.is_none() && spent + cost + if line.keep { 0 } else { reserve } <= room)
                || (line.keep && cost <= reserve && spent + cost <= room)
            {
                if line.keep {
                    reserve = reserve.saturating_sub(cost);
                }
                spent += cost;
                mark = output.after;
                fitted.lines.push(output);
            } else {
                cut_at.get_or_insert(fitted.lines.len());
                fitted.budget_cut += 1;
                complete = false;
            }
        }
        numbers.rewind(mark);
        if complete {
            fitted.shortened += line.cut;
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
            Output {
                text: format!(
                    "… {}: tabref see --all",
                    quantity(fitted.budget_cut, "more line")
                ),
                ids: Vec::new(),
                after: numbers.mark(),
            },
        );
    }
    fitted
}
