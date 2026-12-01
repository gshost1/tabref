use tabref_core::contract::{Control, NodeId};

use super::ref_book::Numbering;
use super::tokens::control_token;

const PACK_MAX: usize = 110;

pub(super) enum Part<'a> {
    Text(NodeId, String),
    Control(&'a Control),
    Separator(&'static str),
}

impl Part<'_> {
    fn render(
        &self,
        numbers: &mut Numbering<'_>,
        url: &str,
    ) -> (String, Option<NodeId>, Option<u32>) {
        match self {
            Self::Text(id, text) => (text.clone(), Some(*id), None),
            Self::Control(control) => {
                let number = if control.addressable {
                    numbers.number(control.id)
                } else {
                    None
                };
                (
                    control_token(control, number, url),
                    Some(control.id),
                    number,
                )
            }
            Self::Separator(text) => ((*text).to_owned(), None, None),
        }
    }
}

#[derive(Default)]
pub(super) struct Line<'a> {
    pub depth: usize,
    pub prefix: String,
    pub ids: Vec<NodeId>,
    pub parts: Vec<Part<'a>>,
    pub title: Option<Title>,
    pub bullet: bool,
    pub wrap: bool,
    pub keep: bool,
    pub code_cut: usize,
    pub paragraph_cut: usize,
    pub window: Option<WindowCut>,
    pub unloaded: Option<Unloaded>,
}

pub(super) struct Title {
    pub id: NodeId,
    pub text: String,
    pub from_page: bool,
}

#[derive(Clone, Copy)]
pub(super) enum WindowKind {
    Items,
    Rows,
}

impl WindowKind {
    pub(super) fn noun(self) -> &'static str {
        match self {
            Self::Items => "item",
            Self::Rows => "row",
        }
    }
}

pub(super) struct WindowCut {
    pub kind: WindowKind,
    pub count: usize,
    pub hint: String,
}

pub(super) struct Unloaded {
    pub kind: WindowKind,
    pub count: u32,
    pub label: Option<String>,
    pub start: usize,
}

pub(super) struct Output {
    pub text: String,
    ids: Vec<NodeId>,
    pub after: u32,
    spans: Vec<Span>,
}

struct Span {
    id: NodeId,
    start: usize,
    end: usize,
    after: u32,
    reference: Option<u32>,
    atomic: bool,
}

impl Output {
    pub(super) fn cost(&self) -> usize {
        self.text.chars().count() + 1
    }

    pub(super) fn plain(depth: usize, text: String, after: u32) -> Self {
        output(depth, text, Vec::new(), Vec::new(), after)
    }

    pub(super) fn printed(&self) -> impl Iterator<Item = NodeId> {
        self.ids
            .iter()
            .copied()
            .chain(self.spans.iter().map(|span| span.id))
    }

    pub(super) fn last_ref(&self) -> Option<u32> {
        self.spans.iter().rev().find_map(|span| span.reference)
    }

    pub(super) fn clip(&mut self, limit: usize, before: u32) {
        let Some((mut keep, _)) = self.text.char_indices().nth(limit - 1) else {
            return;
        };
        if let Some(span) = self
            .spans
            .iter()
            .find(|span| span.atomic && span.start < keep && keep < span.end)
        {
            keep = span.start;
        }
        self.text.truncate(keep);
        self.text.push('…');
        self.spans.retain(|span| span.start < keep);
        self.after = self.spans.last().map_or(before, |span| span.after);
    }
}

impl Line<'_> {
    pub(super) fn render(
        &self,
        numbers: &mut Numbering<'_>,
        url: &str,
        mut emit: impl FnMut(Output, u32) -> u32,
    ) {
        let mut before = numbers.mark();
        let mut depth = self.depth;
        let mut bullet = self.bullet;
        let mut prefix = if bullet {
            "- ".to_owned()
        } else {
            String::new()
        };
        let mut ids = self.ids.clone();
        if let Some(title) = &self.title {
            if prefix.is_empty() && title.from_page && starts_like_structure(&title.text) {
                prefix.push('\\');
            }
            prefix.push_str(&title.text);
            let mark = numbers.mark();
            let mut proposed = prefix.clone();
            join(&mut proposed, &self.prefix);
            for part in &self.parts {
                let (text, _, _) = part.render(numbers, url);
                append(&mut proposed, part, &text);
            }
            numbers.rewind(mark);
            if depth * 2 + proposed.chars().count() <= PACK_MAX {
                join(&mut prefix, &self.prefix);
                ids.insert(0, title.id);
            } else {
                numbers.rewind(emit(
                    output(
                        depth,
                        std::mem::take(&mut prefix),
                        vec![title.id],
                        Vec::new(),
                        mark,
                    ),
                    before,
                ));
                before = numbers.mark();
                depth += 1;
                bullet = false;
                prefix.clone_from(&self.prefix);
            }
        } else {
            prefix.push_str(&self.prefix);
        }
        let mut previous_control = false;
        let mut spans = Vec::new();
        for part in &self.parts {
            let mark = numbers.mark();
            let (mut text, mut id, mut reference) = part.render(numbers, url);
            let control = matches!(part, Part::Control(_));
            if self.wrap
                && previous_control
                && control
                && depth * 2 + prefix.chars().count() + 1 + text.chars().count() > PACK_MAX
            {
                numbers.rewind(emit(
                    output(
                        depth,
                        std::mem::take(&mut prefix),
                        std::mem::take(&mut ids),
                        std::mem::take(&mut spans),
                        mark,
                    ),
                    before,
                ));
                before = numbers.mark();
                (text, id, reference) = part.render(numbers, url);
                if bullet {
                    depth += 1;
                    bullet = false;
                }
            }
            if prefix.is_empty() && matches!(part, Part::Text(..)) && starts_like_structure(&text) {
                text.insert(0, '\\');
            }
            append(&mut prefix, part, &text);
            if let Some(id) = id {
                let end = depth * 2 + prefix.len();
                spans.push(Span {
                    id,
                    start: end - text.len(),
                    end,
                    after: numbers.mark(),
                    reference,
                    atomic: control,
                });
            }
            previous_control = control;
        }
        if !prefix.trim().is_empty() {
            numbers.rewind(emit(
                output(depth, prefix, ids, spans, numbers.mark()),
                before,
            ));
        }
    }
}

fn starts_like_structure(text: &str) -> bool {
    [
        "#",
        "--",
        "- ",
        "…",
        "page ",
        "table ",
        "list ",
        "dialog ",
        "alert ",
        "frame ",
        "frames:",
        "not read:",
    ]
    .iter()
    .any(|start| text.starts_with(start))
}

fn output(depth: usize, text: String, ids: Vec<NodeId>, spans: Vec<Span>, after: u32) -> Output {
    Output {
        text: format!("{}{text}", "  ".repeat(depth))
            .trim_end()
            .to_owned(),
        ids,
        after,
        spans,
    }
}

fn append(prefix: &mut String, part: &Part<'_>, text: &str) {
    if matches!(part, Part::Separator(_)) {
        prefix.push_str(text);
    } else {
        join(prefix, text);
    }
}

fn join(prefix: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    if !prefix.is_empty() && !prefix.ends_with(' ') {
        prefix.push(' ');
    }
    prefix.push_str(text);
}
