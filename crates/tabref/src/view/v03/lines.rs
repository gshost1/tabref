use tabref_core::contract::{Control, NodeId};

use super::ref_book::Numbering;
use super::tokens::control_token;

const PACK_MAX: usize = 110;

pub(super) enum Part<'a> {
    Text(NodeId, String),
    Control(&'a Control),
    Separator(&'static str),
    BlockRef(NodeId),
}

impl Part<'_> {
    fn render(&self, numbers: &mut Numbering<'_>, url: &str) -> (String, Option<NodeId>) {
        match self {
            Self::Text(id, text) => (text.clone(), Some(*id)),
            Self::Control(control) => {
                let number = if control.addressable {
                    numbers.number(control.id)
                } else {
                    None
                };
                (control_token(control, number, url), Some(control.id))
            }
            Self::Separator(text) => ((*text).to_owned(), None),
            Self::BlockRef(id) => (
                numbers
                    .number(*id)
                    .map_or_else(String::new, |number| format!("[e{number}]")),
                Some(*id),
            ),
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
    pub wrap: bool,
    pub keep: bool,
    pub cut: usize,
    pub rows: Option<RowCut>,
}

pub(super) struct Title {
    pub id: NodeId,
    pub text: String,
    pub referenced: bool,
}

#[derive(Clone)]
pub(super) struct RowCut {
    pub count: usize,
    pub hint: String,
}

pub(super) struct Output {
    pub text: String,
    pub ids: Vec<NodeId>,
    pub after: u32,
}

impl Output {
    pub(super) fn cost(&self) -> usize {
        self.text.chars().count() + 1
    }
}

impl Line<'_> {
    pub(super) fn render(&self, numbers: &mut Numbering<'_>, url: &str) -> Vec<Output> {
        let mut out = Vec::new();
        let mut depth = self.depth;
        let mut prefix = self.prefix.clone();
        let mut ids = self.ids.clone();
        if let Some(title) = &self.title {
            let text = title.render(numbers);
            let mark = numbers.mark();
            let mut proposed = text.clone();
            join(&mut proposed, &prefix);
            for part in &self.parts {
                let (text, _) = part.render(numbers, url);
                append(&mut proposed, part, &text);
            }
            numbers.rewind(mark);
            if depth * 2 + proposed.chars().count() <= PACK_MAX {
                prefix = text;
                join(&mut prefix, &self.prefix);
                ids.insert(0, title.id);
            } else {
                out.push(output(depth, text, vec![title.id], mark));
                depth += 1;
            }
        }
        let mut previous_control = false;
        for part in &self.parts {
            let mark = numbers.mark();
            let (text, id) = part.render(numbers, url);
            let control = matches!(part, Part::Control(_));
            if self.wrap
                && previous_control
                && control
                && depth * 2 + prefix.chars().count() + 1 + text.chars().count() > PACK_MAX
            {
                out.push(output(
                    depth,
                    std::mem::take(&mut prefix),
                    std::mem::take(&mut ids),
                    mark,
                ));
            }
            append(&mut prefix, part, &text);
            ids.extend(id);
            previous_control = control;
        }
        if !prefix.trim().is_empty() {
            out.push(output(depth, prefix, ids, numbers.mark()));
        }
        out
    }
}

impl Title {
    pub(super) fn render(&self, numbers: &mut Numbering<'_>) -> String {
        if self.referenced
            && let Some(number) = numbers.number(self.id)
        {
            format!("[e{number}] {}", self.text)
        } else {
            self.text.clone()
        }
    }
}

fn output(depth: usize, text: String, ids: Vec<NodeId>, after: u32) -> Output {
    Output {
        text: format!("{}{text}", "  ".repeat(depth))
            .trim_end()
            .to_owned(),
        ids,
        after,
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
