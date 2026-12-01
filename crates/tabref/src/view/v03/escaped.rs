use tabref_page::escape_line;

pub(super) fn printed_text_width(text: &str) -> usize {
    text.chars()
        .map(|ch| 1 + usize::from(matches!(ch, '[' | ']')))
        .sum()
}

pub(super) fn starts_like_structure(text: &str) -> bool {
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

#[derive(Clone, Default)]
pub(super) struct Escaped {
    pub text: String,
    pub extra: Vec<usize>,
}

impl From<String> for Escaped {
    fn from(text: String) -> Self {
        Self {
            text,
            extra: Vec::new(),
        }
    }
}

impl Escaped {
    pub fn push_str(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn append(&mut self, other: &Self) {
        let start = self.text.len();
        self.extra
            .extend(other.extra.iter().map(|offset| start + offset));
        self.text.push_str(&other.text);
    }

    pub fn push_escape(&mut self, rendered: &str) {
        let start = self.text.len();
        self.extra.extend(
            rendered
                .char_indices()
                .take(rendered.chars().count().saturating_sub(1))
                .map(|(offset, _)| start + offset),
        );
        self.text.push_str(rendered);
    }

    pub fn push_page_text(&mut self, text: &str, escape_start: bool) {
        for (offset, ch) in text.char_indices() {
            match ch {
                '[' => self.push_escape("\\["),
                ']' => self.push_escape("\\]"),
                _ => {
                    if offset == 0 && escape_start {
                        self.extra.push(self.text.len());
                        self.text.push('\\');
                    }
                    self.text.push(ch);
                }
            }
        }
    }

    pub fn push_quoted(&mut self, text: &str, brackets: bool) {
        self.text.push('"');
        for ch in text.chars() {
            match ch {
                '[' if brackets => self.push_escape("\\["),
                ']' if brackets => self.push_escape("\\]"),
                ' '..='~' if ch != '"' && ch != '\\' => self.text.push(ch),
                _ => {
                    let mut bytes = [0; 4];
                    let raw: &str = ch.encode_utf8(&mut bytes);
                    let quoted = escape_line(raw, true);
                    if quoted == raw {
                        self.text.push(ch);
                    } else if !quoted.is_empty() {
                        self.push_escape(&quoted);
                    }
                }
            }
        }
        self.text.push('"');
    }

    pub fn boundary(text: &str, extra: &[usize], count: usize) -> usize {
        let mut extra = extra.iter().copied().peekable();
        text.char_indices()
            .filter(|(offset, _)| {
                if extra.peek() == Some(offset) {
                    extra.next();
                    false
                } else {
                    true
                }
            })
            .take(count)
            .last()
            .map_or(0, |(offset, ch)| offset + ch.len_utf8())
    }
}
