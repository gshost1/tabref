use tabref_core::contract::{Block, BlockKind, Item};

use super::body::{Layout, inline_parts};
use super::lines::{Line, Part, RowCut};

pub(super) const DEFAULT_ROWS: usize = 20;

enum Omitted {
    Before(usize),
    After(usize),
}

impl<'a> Layout<'a> {
    pub(super) fn list(&mut self, block: &'a Block, depth: usize) {
        let items: Vec<_> = blocks(block)
            .filter(|item| item.kind == BlockKind::ListItem)
            .collect();
        let count = items.len();
        if count == 0 && !block.items.is_empty() {
            self.children(block, depth);
            return;
        }
        self.lines
            .push(self.label_line(block, format!("{count} items:"), depth));
        let range = self.bounds(count);
        if range.start > 0 {
            self.marker(depth, "items", count, Omitted::Before(range.start));
        }
        for item in &items[range.clone()] {
            let before = self.lines.len();
            self.block(item, depth);
            if let Some(first) = self.lines.get_mut(before) {
                first.prefix.insert_str(0, "- ");
            } else {
                self.lines.push(Line {
                    depth,
                    prefix: "-".to_owned(),
                    ids: vec![item.id],
                    ..Line::default()
                });
            }
            for line in &mut self.lines[before + 1..] {
                line.depth = line.depth.max(depth + 1);
            }
        }
        if range.end < count {
            self.marker(depth, "items", count, Omitted::After(count - range.end));
        }
    }

    pub(super) fn table(&mut self, block: &'a Block, depth: usize) {
        let mut rows = Vec::new();
        collect_rows(block, &mut rows);
        if rows.is_empty() && !block.items.is_empty() {
            self.children(block, depth);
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
        let mut label = self.label_line(block, format!("table {count} rows:"), depth);
        if headers > 0 {
            label.ids.push(rows[0].id);
            label.parts.extend(cells(rows[0]));
        }
        self.lines.push(label);
        for row in rows.iter().take(headers).skip(1) {
            self.push_row(row, depth + 1, None);
        }
        let range = self.bounds(count);
        if range.start > 0 {
            self.marker(depth + 1, "rows", count, Omitted::Before(range.start));
        }
        for index in range.clone() {
            self.push_row(
                rows[index + headers],
                depth + 1,
                self.opts.rows.map(|_| index + 1),
            );
        }
        if range.end < count {
            self.marker(depth + 1, "rows", count, Omitted::After(count - range.end));
        }
    }

    fn push_row(&mut self, row: &'a Block, depth: usize, position: Option<usize>) {
        self.lines.push(Line {
            depth,
            prefix: position.map_or_else(String::new, |position| format!("#{position}")),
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

    fn marker(&mut self, depth: usize, noun: &str, total: usize, omitted: Omitted) {
        let (count, first, text) = match omitted {
            Omitted::Before(count) => (count, 1, format!("{count} {noun} before these")),
            Omitted::After(count) => (count, total - count + 1, format!("{count} more {noun}")),
        };
        let hint = format!("tabref see --rows {first}-");
        self.lines.push(Line {
            depth,
            prefix: format!("… {text} ({total} in all): {hint}"),
            rows: Some(RowCut { count, hint }),
            ..Line::default()
        });
    }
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
