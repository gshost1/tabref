use tabref_core::contract::{Block, BlockKind, Item};

use super::body::{Layout, inline_parts, label_line, quantity};
use super::escaped::Escaped;
use super::lines::{Line, Part, Unloaded, WindowCut, WindowKind};
use super::tokens::quote_label;

pub(super) const DEFAULT_ROWS: usize = 20;

enum Omitted {
    Before(usize),
    After(usize),
}

struct Below<'a> {
    kind: WindowKind,
    start: usize,
    total: usize,
    range: &'a std::ops::Range<usize>,
}

impl<'a> Layout<'a> {
    pub(super) fn list(&mut self, block: &'a Block, depth: usize) {
        let start = self.lines.len();
        let count = blocks(block)
            .filter(|item| item.kind == BlockKind::ListItem)
            .count();
        if count == 0 && !block.items.is_empty() && block_label(block).is_none() {
            self.children(block, depth);
            let range = 0..0;
            self.unloaded(
                block,
                depth,
                Below {
                    kind: WindowKind::Items,
                    start,
                    total: count,
                    range: &range,
                },
            );
            return;
        }
        let count_label = quantity(count, "item");
        let title = container_title("list", block_label(block), &count_label);
        self.lines.push(label_line(block, title, depth));
        let range = self.bounds(count);
        let mut pending = 0;
        let mut position = 0;
        for (index, item) in block.items.iter().enumerate() {
            let Item::Block(item) = item else {
                continue;
            };
            if item.kind != BlockKind::ListItem {
                continue;
            }
            self.items(&block.items[pending..index], depth);
            pending = index + 1;
            if position == 0 && range.start > 0 {
                self.marker(
                    depth,
                    WindowKind::Items,
                    count,
                    Omitted::Before(range.start),
                );
            }
            if position == range.end {
                self.marker(
                    depth,
                    WindowKind::Items,
                    count,
                    Omitted::After(count - range.end),
                );
            }
            let show = range.contains(&position);
            position += 1;
            if !show {
                continue;
            }
            let before = self.lines.len();
            self.block(item, depth);
            if let Some(first) = self.lines.get_mut(before) {
                first.bullet = true;
            } else {
                self.lines.push(Line {
                    depth,
                    prefix: "-".to_owned().into(),
                    ids: vec![item.id],
                    ..Line::default()
                });
            }
            for line in &mut self.lines[before + 1..] {
                line.depth = line.depth.max(depth + 1);
            }
        }
        self.items(&block.items[pending..], depth);
        self.unloaded(
            block,
            depth,
            Below {
                kind: WindowKind::Items,
                start,
                total: count,
                range: &range,
            },
        );
    }

    pub(super) fn table(&mut self, block: &'a Block, depth: usize) {
        let start = self.lines.len();
        let mut rows = Vec::new();
        collect_rows(block, &mut rows);
        if rows.is_empty() && !block.items.is_empty() && block_label(block).is_none() {
            self.children(block, depth);
            let range = 0..0;
            self.unloaded(
                block,
                depth,
                Below {
                    kind: WindowKind::Rows,
                    start,
                    total: 0,
                    range: &range,
                },
            );
            return;
        }
        let headers = rows
            .iter()
            .take_while(|row| {
                row.items.iter().any(
                    |item| matches!(item, Item::Block(cell) if cell.kind == BlockKind::HeaderCell),
                ) && blocks(row).all(|cell| cell.kind == BlockKind::HeaderCell)
            })
            .count();
        let count = rows.len() - headers;
        let count_label = quantity(count, "row");
        let title = container_title("table", block_label(block), &count_label);
        let mut label = label_line(block, title, depth);
        if headers > 0 {
            label.ids.push(rows[0].id);
            label.parts.extend(cells(rows[0]));
        }
        self.lines.push(label);
        if rows.is_empty() {
            self.children(block, depth + 1);
        }
        for row in rows.iter().take(headers).skip(1) {
            self.push_row(row, depth + 1, None);
        }
        let range = self.bounds(count);
        if range.start > 0 {
            self.marker(
                depth + 1,
                WindowKind::Rows,
                count,
                Omitted::Before(range.start),
            );
        }
        for index in range.clone() {
            self.push_row(
                rows[index + headers],
                depth + 1,
                self.opts.rows.map(|_| index + 1),
            );
        }
        if range.end < count {
            self.marker(
                depth + 1,
                WindowKind::Rows,
                count,
                Omitted::After(count - range.end),
            );
        }
        self.unloaded(
            block,
            depth + 1,
            Below {
                kind: WindowKind::Rows,
                start,
                total: count,
                range: &range,
            },
        );
    }

    fn unloaded(&mut self, block: &Block, depth: usize, below: Below<'_>) {
        if let Some(count) = block
            .rows_below
            .filter(|&count| count > 0)
            .map(|count| unprinted_below(below.total, below.range, count))
            .filter(|&count| count > 0)
        {
            self.lines.push(Line {
                depth,
                unloaded: Some(Unloaded {
                    kind: below.kind,
                    count,
                    start: below.start,
                    label: block_label(block).map(str::to_owned),
                }),
                ..Line::default()
            });
        }
    }

    fn push_row(&mut self, row: &'a Block, depth: usize, position: Option<usize>) {
        self.lines.push(Line {
            depth,
            prefix: position
                .map_or_else(String::new, |position| format!("#{position}"))
                .into(),
            ids: vec![row.id],
            parts: cells(row),
            keep: self.opts.rows.is_some_and(|rows| {
                rows.last
                    .is_some_and(|last| last.saturating_sub(rows.first) < 10)
            }),
            ..Line::default()
        });
    }

    fn bounds(&self, count: usize) -> std::ops::Range<usize> {
        let first = self
            .opts
            .rows
            .map_or(1, |rows| rows.first)
            .saturating_sub(1)
            .min(count);
        let last = self
            .opts
            .rows
            .map_or(Some(DEFAULT_ROWS), |rows| rows.last)
            .unwrap_or(count)
            .min(count)
            .max(first);
        first..last
    }

    fn marker(&mut self, depth: usize, kind: WindowKind, total: usize, omitted: Omitted) {
        let noun = kind.noun();
        let (count, first, text) = match omitted {
            Omitted::Before(count) => (count, 1, format!("{} before these", quantity(count, noun))),
            Omitted::After(count) => (
                count,
                total - count + 1,
                quantity(count, &format!("more {noun}")),
            ),
        };
        let hint = format!("tabref see --rows {first}-");
        self.lines.push(Line {
            depth,
            prefix: format!("… {text} ({total} in all): {hint}").into(),
            window: Some(WindowCut { kind, count, hint }),
            ..Line::default()
        });
    }
}

fn unprinted_below(total: usize, range: &std::ops::Range<usize>, below: u32) -> u32 {
    let below = below as usize;
    if below > total {
        return below as u32;
    }
    let suffix_start = total - below + 1;
    let printed_start = range.start + 1;
    let printed_end = range.end;
    let start = suffix_start.max(printed_start);
    let overlap = printed_end
        .saturating_sub(start.saturating_sub(1))
        .min(below);
    (below - overlap) as u32
}

fn container_title(kind: &str, label: Option<&str>, count: &str) -> Escaped {
    let mut title = Escaped::default();
    if let Some(label) = label {
        title.push_str(kind);
        title.push_str(" ");
        title.append(&quote_label(label));
        title.push_str(" ");
    } else if kind == "table" {
        title.push_str("table ");
    }
    title.push_str(count);
    title.push_str(":");
    title
}

fn block_label(block: &Block) -> Option<&str> {
    block.label.as_deref().filter(|label| !label.is_empty())
}

fn blocks(block: &Block) -> impl Iterator<Item = &Block> {
    block.items.iter().filter_map(|item| match item {
        Item::Block(block) => Some(block),
        _ => None,
    })
}

fn collect_rows<'a>(block: &'a Block, rows: &mut Vec<&'a Block>) {
    for child in blocks(block) {
        match child.kind {
            BlockKind::Row => rows.push(child),
            BlockKind::Table => {}
            _ => collect_rows(child, rows),
        }
    }
}

fn cells(row: &Block) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut found = false;
    for cell in
        blocks(row).filter(|cell| matches!(cell.kind, BlockKind::Cell | BlockKind::HeaderCell))
    {
        if found {
            parts.push(Part::Separator(" | "));
        }
        parts.extend(inline_parts(cell));
        found = true;
    }
    if found { parts } else { inline_parts(row) }
}
