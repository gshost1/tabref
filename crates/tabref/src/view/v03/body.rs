use std::collections::HashSet;

use tabref_core::contract::{Block, BlockKind, Control, Item, NodeId, PageModel};
use tabref_page::{cut_chars, squash};

use super::ViewOptions;
use super::lines::{Line, Part, Title};
use super::tokens::{escape_brackets, quote};

const PROSE_MAX: usize = 700;
const PRE_LINES: usize = 40;

pub(super) struct Layout<'a> {
    pub lines: Vec<Line<'a>>,
    pub opts: &'a ViewOptions,
    refable: HashSet<NodeId>,
}

impl<'a> Layout<'a> {
    pub(super) fn new(model: &PageModel, opts: &'a ViewOptions) -> Self {
        Self {
            lines: Vec::new(),
            opts,
            refable: model.ref_order.iter().map(|node| node.id).collect(),
        }
    }

    pub(super) fn node(&mut self, node: Node<'a>, depth: usize) {
        match node {
            Node::Block(block) => self.block(block, depth),
            Node::Control(control) => self.lines.push(Line {
                depth,
                parts: vec![Part::Control(control)],
                ..Line::default()
            }),
            Node::Text(id, text) => self.flow(&[Flow::Text(id, text)], depth),
        }
    }

    pub(super) fn block(&mut self, block: &'a Block, depth: usize) {
        match &block.kind {
            BlockKind::List => self.list(block, depth),
            BlockKind::Table => self.table(block, depth),
            BlockKind::Heading(level) => {
                if level > &0 {
                    let mut line = self.label_line(block, "#".repeat(usize::from(*level)), depth);
                    let mut parts = inline_parts(block);
                    if parts.is_empty() {
                        if let Some(label) = &block.label {
                            parts.push(Part::Text(block.id, plain(label)));
                        } else {
                            return;
                        }
                    }
                    line.parts.extend(parts);
                    self.lines.push(line);
                }
            }
            BlockKind::Dialog => {
                let title = block
                    .label
                    .as_deref()
                    .filter(|label| !label.is_empty())
                    .map_or_else(
                        || "dialog:".to_owned(),
                        |label| format!("dialog {}:", quote(label)),
                    );
                let line = self.label_line(block, title, depth);
                self.lines.push(line);
                self.children(block, depth + 1);
            }
            BlockKind::Pre => self.pre(block, depth),
            BlockKind::Dialogs => self.children(block, depth),
            _ => self.group(block, depth),
        }
    }

    pub(super) fn children(&mut self, block: &'a Block, depth: usize) {
        let mut flow = Vec::new();
        for item in &block.items {
            match item {
                Item::Text { id, text } => flow.push(Flow::Text(*id, text)),
                Item::Control(control) => flow.push(Flow::Control(control)),
                Item::Break { .. } => {
                    self.flow(&flow, depth);
                    flow.clear();
                }
                Item::Block(inner) => {
                    self.flow(&flow, depth);
                    flow.clear();
                    self.block(inner, depth);
                }
            }
        }
        self.flow(&flow, depth);
    }

    fn group(&mut self, block: &'a Block, depth: usize) {
        let label = block.label.as_deref().filter(|label| !label.is_empty());
        let label = match (&block.kind, label) {
            (BlockKind::Frame, Some(label)) => Some(format!("frame {}", quote(label))),
            (BlockKind::Frame, None) => Some("frame".to_owned()),
            (_, Some(label)) => Some(plain(label)),
            (BlockKind::Landmark(kind), None) => Some(plain(kind)),
            (BlockKind::Details, None) => Some("details".to_owned()),
            (BlockKind::Term, None) => Some("term".to_owned()),
            (BlockKind::Description, None) => Some("description".to_owned()),
            (BlockKind::Quote, None) => Some("quote".to_owned()),
            _ => None,
        };
        let Some(label) =
            label.or_else(|| self.refable.contains(&block.id).then(|| "group".to_owned()))
        else {
            self.children(block, depth);
            return;
        };
        let title = Title {
            id: block.id,
            text: format!("{label}:"),
            referenced: self.refable.contains(&block.id),
        };
        let before = self.lines.len();
        self.children(block, depth + 1);
        if let [line] = &mut self.lines[before..]
            && line.title.is_none()
            && line.prefix.is_empty()
            && line.rows.is_none()
            && (!matches!(block.kind, BlockKind::Frame) || block.label.is_none())
        {
            line.depth = depth;
            line.title = Some(title);
        } else {
            self.lines
                .insert(before, self.label_line(block, title.text, depth));
        }
    }

    fn pre(&mut self, block: &'a Block, depth: usize) {
        let before = self.lines.len();
        for item in &block.items {
            match item {
                Item::Text { id, text } => {
                    self.lines
                        .extend(
                            text.lines()
                                .filter(|line| !line.trim().is_empty())
                                .map(|line| Line {
                                    depth,
                                    parts: vec![Part::Text(*id, escape_brackets(line))],
                                    ..Line::default()
                                }),
                        );
                }
                Item::Block(block) => self.block(block, depth),
                Item::Control(control) => self.node(Node::Control(control), depth),
                Item::Break { .. } => {}
            }
        }
        let added = self.lines.len() - before;
        if !self.opts.full && added > PRE_LINES {
            self.lines.truncate(before + PRE_LINES);
            self.lines.push(Line {
                depth,
                prefix: format!("… {} more lines: tabref see --full", added - PRE_LINES),
                cut: added - PRE_LINES,
                ..Line::default()
            });
        }
        if self.refable.contains(&block.id) {
            self.lines
                .insert(before, self.label_line(block, "pre:".to_owned(), depth));
        }
    }

    pub(super) fn label_line(&self, block: &Block, label: String, depth: usize) -> Line<'a> {
        if self.refable.contains(&block.id) {
            Line {
                depth,
                parts: vec![Part::BlockRef(block.id), Part::Text(block.id, label)],
                ..Line::default()
            }
        } else {
            Line {
                depth,
                prefix: label,
                ids: vec![block.id],
                ..Line::default()
            }
        }
    }

    fn flow(&mut self, items: &[Flow<'a>], depth: usize) {
        let mut line = Line {
            depth,
            wrap: true,
            ..Line::default()
        };
        let mut cut = 0;
        for item in items {
            match item {
                Flow::Text(id, text) => {
                    let mut text = plain(text);
                    if text.is_empty() {
                        continue;
                    }
                    let len = text.chars().count();
                    if !self.opts.full && len > PROSE_MAX {
                        text = cut_chars(&text, PROSE_MAX);
                        cut += 1;
                    }
                    if line.parts.is_empty() {
                        text = escape_line_start(text);
                    }
                    line.parts.push(Part::Text(*id, text));
                }
                Flow::Control(control) => line.parts.push(Part::Control(control)),
            }
        }
        if !line.parts.is_empty() {
            self.lines.push(line);
        }
        if cut > 0 {
            self.lines.push(Line {
                depth,
                prefix: format!("… {}: tabref see --full", quantity(cut, "more paragraph")),
                cut,
                ..Line::default()
            });
        }
    }
}

pub(super) fn inline_parts(block: &Block) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    for item in &block.items {
        match item {
            Item::Text { id, text } => {
                let text = plain(text);
                if !text.is_empty() {
                    parts.push(Part::Text(*id, text));
                }
            }
            Item::Control(control) => parts.push(Part::Control(control)),
            Item::Block(inner) => parts.extend(inline_parts(inner)),
            Item::Break { .. } => {}
        }
    }
    parts
}

pub(super) enum Node<'a> {
    Block(&'a Block),
    Control(&'a Control),
    Text(NodeId, &'a str),
}

pub(super) fn find(block: &Block, id: NodeId) -> Option<Node<'_>> {
    if block.id == id {
        return Some(Node::Block(block));
    }
    block.items.iter().find_map(|item| match item {
        Item::Block(child) => find(child, id),
        Item::Control(control) if control.id == id => Some(Node::Control(control)),
        Item::Text { id: node, text } if *node == id => Some(Node::Text(*node, text)),
        _ => None,
    })
}

pub(super) fn main_block(body: &Block) -> &Block {
    let mut candidates = Vec::new();
    collect_main(body, &mut candidates);
    candidates
        .into_iter()
        .max_by_key(|block| text_size(block))
        .filter(|block| text_size(block) > 0)
        .unwrap_or(body)
}

fn collect_main<'a>(body: &'a Block, found: &mut Vec<&'a Block>) {
    for item in &body.items {
        if let Item::Block(block) = item {
            if matches!(&block.kind, BlockKind::Landmark(kind) if kind == "main") {
                found.push(block);
            } else {
                collect_main(block, found);
            }
        }
    }
}

fn text_size(block: &Block) -> usize {
    block
        .items
        .iter()
        .map(|item| match item {
            Item::Text { text, .. } => text.trim().chars().count(),
            Item::Control(control) => control.name.chars().count(),
            Item::Block(block) => text_size(block),
            Item::Break { .. } => 0,
        })
        .sum()
}

enum Flow<'a> {
    Text(NodeId, &'a str),
    Control(&'a Control),
}

pub(super) fn plain(text: &str) -> String {
    escape_brackets(&squash(text))
}

pub(super) fn quantity(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{suffix}")
}

fn escape_line_start(text: String) -> String {
    if [
        "#",
        "--",
        "dialog ",
        "alert ",
        "frame ",
        "frames:",
        "not read:",
        "page ",
        "table ",
        "…",
        "- ",
        "> ",
        "| ",
    ]
    .iter()
    .any(|start| text.starts_with(start))
    {
        format!("\\{text}")
    } else {
        text
    }
}
