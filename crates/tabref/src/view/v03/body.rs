use tabref_core::contract::{Block, BlockKind, Control, Item, NodeId};
use tabref_page::{cut_chars, squash};

use super::ViewOptions;
use super::escaped::Escaped;
use super::lines::{Line, Part, Title};
use super::tokens::{CONTROL_NAME_MAX, has_token, quote_label};

const PROSE_MAX: usize = 700;
const PRE_LINES: usize = 40;

pub(super) struct Layout<'a> {
    pub lines: Vec<Line<'a>>,
    pub opts: &'a ViewOptions,
}

impl<'a> Layout<'a> {
    pub(super) fn new(opts: &'a ViewOptions) -> Self {
        Self {
            lines: Vec::new(),
            opts,
        }
    }

    pub(super) fn node(&mut self, node: Node<'a>, depth: usize) {
        match node {
            Node::Block(block) => self.block(block, depth),
            Node::Control(control) => self.flow(&[Flow::Control(control)], depth),
            Node::Text(id, text) => self.flow(&[Flow::Text(id, text)], depth),
        }
    }

    pub(super) fn block(&mut self, block: &'a Block, depth: usize) {
        match &block.kind {
            BlockKind::List => self.list(block, depth),
            BlockKind::Table => self.table(block, depth),
            BlockKind::Heading(level) => {
                let mut parts = inline_parts(block);
                if parts.is_empty() {
                    let Some(label) = block.label.as_deref().map(squash).filter(|s| !s.is_empty())
                    else {
                        return;
                    };
                    parts.push(Part::Text(block.id, label));
                }
                let mut line =
                    label_line(block, "#".repeat(usize::from((*level).clamp(1, 6))), depth);
                line.parts = parts;
                self.lines.push(line);
            }
            BlockKind::Dialog | BlockKind::AlertDialog => {
                let kind = if block.kind == BlockKind::AlertDialog {
                    "alert"
                } else {
                    "dialog"
                };
                let title = block
                    .label
                    .as_deref()
                    .filter(|label| !label.is_empty())
                    .map_or_else(
                        || format!("{kind}:").into(),
                        |label| {
                            let mut title = Escaped::from(format!("{kind} "));
                            title.append(&quote_label(label));
                            title.push_str(":");
                            title
                        },
                    );
                let line = label_line(block, title, depth);
                self.lines.push(line);
                self.children(block, depth + 1);
            }
            BlockKind::Pre => self.pre(block, depth),
            BlockKind::Dialogs => self.children(block, depth),
            _ => self.group(block, depth),
        }
    }

    pub(super) fn children(&mut self, block: &'a Block, depth: usize) {
        self.items(&block.items, depth);
    }

    pub(super) fn items(&mut self, items: &'a [Item], depth: usize) {
        let mut flow = Vec::new();
        for item in items {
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
        let from_page = label.is_some() && block.kind != BlockKind::Frame;
        let label = match (&block.kind, label) {
            (BlockKind::Frame, Some(label)) => {
                let mut title = Escaped::from("frame ".to_owned());
                title.append(&quote_label(label));
                Some(title)
            }
            (BlockKind::Frame, None) => Some("frame".to_owned().into()),
            (_, Some(label)) => Some(squash(label).into()),
            (BlockKind::Landmark(kind), None) => {
                let mut title = Escaped::default();
                title.push_page_text(&squash(kind), false);
                Some(title)
            }
            (BlockKind::Details, None) => Some("details".to_owned().into()),
            (BlockKind::Term, None) => Some("term".to_owned().into()),
            (BlockKind::Description, None) => Some("description".to_owned().into()),
            (BlockKind::Quote, None) => Some("quote".to_owned().into()),
            _ => None,
        };
        let Some(mut label) = label else {
            self.children(block, depth);
            return;
        };
        label.push_str(":");
        let title = Title {
            id: block.id,
            text: label,
            from_page,
        };
        let before = self.lines.len();
        self.children(block, depth + 1);
        if let [line] = &mut self.lines[before..]
            && line.title.is_none()
            && line.prefix.text.is_empty()
            && line.window.is_none()
            && (!matches!(block.kind, BlockKind::Frame) || block.label.is_none())
        {
            line.depth = depth;
            line.title = Some(title);
        } else {
            self.lines.insert(
                before,
                Line {
                    depth,
                    title: Some(title),
                    ..Line::default()
                },
            );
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
                                    parts: vec![Part::Text(*id, line.to_owned())],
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
                prefix: format!(
                    "… {}: tabref see --full",
                    quantity(added - PRE_LINES, "more line")
                )
                .into(),
                code_cut: added - PRE_LINES,
                ..Line::default()
            });
        }
    }

    fn flow(&mut self, items: &[Flow<'a>], depth: usize) {
        let parts: Vec<_> = nonduplicated_parts(items).collect();
        let mut rest = parts.into_iter().peekable();
        let mut legacy = Vec::new();
        while let Some(part) = rest.next() {
            if !part.form_item() {
                legacy.push(part);
                continue;
            }
            let mut run = vec![part];
            while rest.peek().is_some_and(Part::form_item) {
                run.extend(rest.next());
            }
            if run.iter().any(Part::form_control) {
                self.flow_line(std::mem::take(&mut legacy), depth, false);
                self.flow_line(run, depth, true);
            } else {
                legacy.extend(run);
            }
        }
        self.flow_line(legacy, depth, false);
    }

    fn flow_line(&mut self, parts: Vec<Part<'a>>, depth: usize, form: bool) {
        let mut line = Line {
            depth,
            wrap: true,
            form,
            ..Line::default()
        };
        line.parts = parts
            .into_iter()
            .map(|part| match part {
                Part::Text(id, mut text) => {
                    let len = text.chars().count();
                    if !self.opts.full && len > PROSE_MAX {
                        text = cut_chars(&text, PROSE_MAX);
                        line.paragraph_cut += 1;
                    }
                    Part::Text(id, text)
                }
                part => part,
            })
            .collect();
        if !line.parts.is_empty() {
            self.lines.push(line);
        }
    }
}

pub(super) fn label_line<'a>(block: &Block, label: impl Into<Escaped>, depth: usize) -> Line<'a> {
    Line {
        depth,
        prefix: label.into(),
        ids: vec![block.id],
        ..Line::default()
    }
}

pub(super) fn inline_parts(block: &Block) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut flow = Vec::new();
    for item in &block.items {
        match item {
            Item::Text { id, text } => flow.push(Flow::Text(*id, text)),
            Item::Control(control) => flow.push(Flow::Control(control)),
            Item::Block(_) | Item::Break { .. } => {
                parts.extend(nonduplicated_parts(&flow));
                flow.clear();
                if let Item::Block(inner) = item {
                    parts.extend(inline_parts(inner));
                }
            }
        }
    }
    parts.extend(nonduplicated_parts(&flow));
    parts
}

fn nonduplicated_parts<'a>(items: &[Flow<'a>]) -> impl Iterator<Item = Part<'a>> {
    let mut parts: Vec<_> = items
        .iter()
        .filter_map(|item| match item {
            Flow::Text(id, text) => {
                let text = squash(text);
                (!text.is_empty()).then_some(Part::Text(*id, text))
            }
            Flow::Control(control) if has_token(control) => Some(Part::Control(control, vec![])),
            Flow::Control(_) => None,
        })
        .collect();
    let mut redundant = vec![false; parts.len()];
    for index in 0..parts.len() {
        let Part::Text(id, text) = &parts[index] else {
            continue;
        };
        if text.chars().count() > CONTROL_NAME_MAX {
            continue;
        }
        let neighbor = [index.checked_sub(1), Some(index + 1)]
            .into_iter()
            .flatten()
            .find(|&neighbor| {
                matches!(parts.get(neighbor), Some(Part::Control(control, _))
                    if squash(&control.name) == *text)
            });
        let id = *id;
        if let Some(Part::Control(_, labels)) = neighbor.and_then(|index| parts.get_mut(index)) {
            labels.push(id);
            redundant[index] = true;
        }
    }
    parts
        .into_iter()
        .zip(redundant)
        .filter_map(|(part, redundant)| (!redundant).then_some(part))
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

pub(super) fn quantity(count: usize, noun: &str) -> String {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{suffix}")
}
