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
    pub cut: usize,
    pub window: Option<WindowCut>,
}

pub(super) struct Title {
    pub id: NodeId,
    pub text: String,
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
        let mut bullet = self.bullet;
        let mut prefix = if bullet {
            "- ".to_owned()
        } else {
            String::new()
        };
        let mut ids = self.ids.clone();
        if let Some(title) = &self.title {
            prefix.push_str(&title.text);
            let mark = numbers.mark();
            let mut proposed = prefix.clone();
            join(&mut proposed, &self.prefix);
            for part in &self.parts {
                let (text, _) = part.render(numbers, url);
                append(&mut proposed, part, &text);
            }
            numbers.rewind(mark);
            if depth * 2 + proposed.chars().count() <= PACK_MAX {
                join(&mut prefix, &self.prefix);
                ids.insert(0, title.id);
            } else {
                out.push(output(
                    depth,
                    std::mem::take(&mut prefix),
                    vec![title.id],
                    mark,
                ));
                depth += 1;
                bullet = false;
                prefix.clone_from(&self.prefix);
            }
        } else {
            prefix.push_str(&self.prefix);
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
                if bullet {
                    depth += 1;
                    bullet = false;
                }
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
