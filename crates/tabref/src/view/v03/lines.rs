use tabref_core::contract::{Control, NodeId};

use super::escaped::{Escaped, printed_text_width, starts_like_structure};
use super::ref_book::Numbering;
use super::tokens::{ControlOptions, format_control};

pub(super) const PACK_MAX: usize = 110;
const ITEM_MAX: usize = 40;

pub(super) enum Part<'a> {
    Text(NodeId, String),
    Control(&'a Control, Vec<NodeId>),
    Separator(&'static str),
}

impl Part<'_> {
    pub(super) fn form_control(&self) -> bool {
        matches!(self, Self::Control(control, _) if matches!(
            control.role.as_str(),
            "textbox" | "textfield" | "searchbox" | "select" | "combobox" | "listbox"
                | "checkbox" | "radio" | "radiobutton" | "switch" | "slider"
                | "stepper" | "spinbutton" | "incrementor"
        ))
    }

    pub(super) fn form_item(&self) -> bool {
        match self {
            Self::Text(_, text) => printed_text_width(text) <= ITEM_MAX,
            Self::Control(control, _) => control.role == "button" || self.form_control(),
            Self::Separator(_) => false,
        }
    }

    fn render(
        &self,
        numbers: &mut Numbering<'_>,
        url: &str,
        options: ControlOptions,
    ) -> (Escaped, Option<NodeId>, Option<u32>) {
        match self {
            Self::Text(id, text) => (text.clone().into(), Some(*id), None),
            Self::Control(control, _) => {
                let number = if control.addressable {
                    numbers.number(control.id)
                } else {
                    None
                };
                (
                    format_control(control, number, url, options),
                    Some(control.id),
                    number,
                )
            }
            Self::Separator(text) => ((*text).to_owned().into(), None, None),
        }
    }
}

#[derive(Default)]
pub(super) struct Line<'a> {
    pub depth: usize,
    pub prefix: Escaped,
    pub ids: Vec<NodeId>,
    pub parts: Vec<Part<'a>>,
    pub title: Option<Title>,
    pub bullet: bool,
    pub wrap: bool,
    pub form: bool,
    pub keep: bool,
    pub code_cut: usize,
    pub paragraph_cut: usize,
    pub window: Option<WindowCut>,
    pub unloaded: Option<Unloaded>,
}

pub(super) struct Title {
    pub id: NodeId,
    pub text: Escaped,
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
    extra: Vec<usize>,
    ids: Vec<NodeId>,
    pub after: u32,
    spans: Vec<Span>,
}

struct Span {
    id: NodeId,
    labels: Vec<NodeId>,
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

    pub(super) fn budget_cost(&self) -> usize {
        self.cost() - self.extra.len()
    }

    pub(super) fn plain(depth: usize, text: impl Into<Escaped>, after: u32) -> Self {
        output(depth, text.into(), Vec::new(), Vec::new(), after)
    }

    pub(super) fn printed(&self) -> impl Iterator<Item = NodeId> {
        self.ids.iter().copied().chain(
            self.spans
                .iter()
                .flat_map(|span| std::iter::once(span.id).chain(span.labels.iter().copied())),
        )
    }

    pub(super) fn last_ref(&self) -> Option<u32> {
        self.spans.iter().rev().find_map(|span| span.reference)
    }

    pub(super) fn clip(&mut self, limit: usize, before: u32) {
        let mut keep = Escaped::boundary(&self.text, &self.extra, limit - 1);
        if let Some(span) = self
            .spans
            .iter()
            .find(|span| span.atomic && span.start < keep && keep < span.end)
        {
            keep = span.start;
        }
        self.text.truncate(keep);
        self.text.push('…');
        self.extra.retain(|offset| *offset < keep);
        self.spans.retain(|span| span.start < keep);
        self.after = self.spans.last().map_or(before, |span| span.after);
    }
}

impl Line<'_> {
    pub(super) fn render(
        &self,
        numbers: &mut Numbering<'_>,
        url: &str,
        options: ControlOptions,
        mut emit: impl FnMut(Output, u32) -> u32,
    ) {
        let mut before = numbers.mark();
        let mut depth = self.depth;
        let mut bullet = self.bullet;
        let mut prefix = if bullet {
            Escaped::from("- ".to_owned())
        } else {
            Escaped::default()
        };
        let mut ids = self.ids.clone();
        if let Some(title) = &self.title {
            if title.from_page {
                let escape_start =
                    prefix.text.is_empty() && starts_like_structure(&title.text.text);
                prefix.push_page_text(&title.text.text, escape_start);
            } else {
                prefix.append(&title.text);
            }
            let mark = numbers.mark();
            let mut proposed = prefix.clone();
            join(&mut proposed, &self.prefix);
            for (index, part) in self.parts.iter().enumerate() {
                let (text, _, _) = part.render(numbers, url, options);
                append(
                    &mut proposed,
                    part,
                    &text,
                    self.flow_separator(index, self.form),
                );
            }
            numbers.rewind(mark);
            if depth * 2 + proposed.text.chars().count() <= PACK_MAX {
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
            prefix.append(&self.prefix);
        }
        let mut spans = Vec::new();
        let mut previous_standalone = false;
        let mut form_end = 0;
        let mut form = false;
        let limit_controls = self.form
            || self
                .parts
                .iter()
                .all(|part| matches!(part, Part::Control(..)));
        for (index, part) in self.parts.iter().enumerate() {
            let mark = numbers.mark();
            let (mut text, mut id, mut reference) = part.render(numbers, url, options);
            let labels = match part {
                Part::Control(_, labels) => Some(labels),
                _ => None,
            };
            let standalone =
                limit_controls && labels.is_some() && text.text.chars().count() > ITEM_MAX;
            if standalone {
                form_end = index + 1;
                form = false;
            } else if self.form && index >= form_end {
                let (len, contains_form) = form_run(&self.parts[index..], numbers, url, options);
                form_end = index + len;
                form = contains_form;
            }
            let separator = self.flow_separator(index, form);
            if self.wrap
                && !spans.is_empty()
                && (standalone
                    || previous_standalone
                    || ((form
                        || labels.is_some() && matches!(self.parts[index - 1], Part::Control(..)))
                        && packed_width(depth, &prefix, part, &text, separator) > PACK_MAX))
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
                (text, id, reference) = part.render(numbers, url, options);
                if bullet {
                    depth += 1;
                    bullet = false;
                }
            }
            let separator = if spans.is_empty() { "" } else { separator };
            let start = append(&mut prefix, part, &text, separator);
            previous_standalone =
                standalone || form && prefix.text[start..].chars().count() > ITEM_MAX;
            if let Some(id) = id {
                let end = depth * 2 + prefix.text.len();
                spans.push(Span {
                    id,
                    labels: labels.cloned().unwrap_or_default(),
                    start: depth * 2 + start,
                    end,
                    after: numbers.mark(),
                    reference,
                    atomic: labels.is_some(),
                });
            }
        }
        if !prefix.text.trim().is_empty() {
            numbers.rewind(emit(
                output(depth, prefix, ids, spans, numbers.mark()),
                before,
            ));
        }
    }

    fn flow_separator(&self, index: usize, form: bool) -> &'static str {
        if form
            && index > 0
            && (matches!(self.parts[index - 1], Part::Text(..))
                || matches!(self.parts[index], Part::Text(..)))
        {
            " · "
        } else {
            ""
        }
    }
}

fn form_run(
    parts: &[Part<'_>],
    numbers: &mut Numbering<'_>,
    url: &str,
    options: ControlOptions,
) -> (usize, bool) {
    let mark = numbers.mark();
    let mut contains_form = false;
    let len = parts
        .iter()
        .take_while(|part| {
            if matches!(part, Part::Control(..))
                && part.render(numbers, url, options).0.text.chars().count() > ITEM_MAX
            {
                return false;
            }
            contains_form |= part.form_control();
            true
        })
        .count();
    numbers.rewind(mark);
    (len, contains_form)
}

fn output(depth: usize, text: Escaped, ids: Vec<NodeId>, spans: Vec<Span>, after: u32) -> Output {
    Output {
        text: format!("{}{}", "  ".repeat(depth), text.text)
            .trim_end()
            .to_owned(),
        extra: text
            .extra
            .into_iter()
            .map(|offset| depth * 2 + offset)
            .collect(),
        ids,
        after,
        spans,
    }
}

fn packed_width(
    depth: usize,
    prefix: &Escaped,
    part: &Part<'_>,
    text: &Escaped,
    separator: &str,
) -> usize {
    let mut proposed = prefix.clone();
    append(&mut proposed, part, text, separator);
    depth * 2 + proposed.text.chars().count()
}

fn append(prefix: &mut Escaped, part: &Part<'_>, text: &Escaped, separator: &str) -> usize {
    if !matches!(part, Part::Separator(_)) && !text.text.is_empty() {
        if separator.is_empty() {
            space(prefix);
        } else {
            prefix.push_str(separator);
        }
    }
    let start = prefix.text.len();
    if matches!(part, Part::Text(..)) {
        prefix.push_page_text(&text.text, start == 0 && starts_like_structure(&text.text));
    } else {
        prefix.append(text);
    }
    start
}

fn join(prefix: &mut Escaped, text: &Escaped) {
    if !text.text.is_empty() {
        space(prefix);
        prefix.append(text);
    }
}

fn space(prefix: &mut Escaped) {
    if !prefix.text.is_empty() && !prefix.text.ends_with(' ') {
        prefix.push_str(" ");
    }
}
