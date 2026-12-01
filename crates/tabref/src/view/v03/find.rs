use std::fmt::Write as _;

use tabref_core::contract::{Control, Hit};
use tabref_page::squash;

use super::RefBook;
use super::ref_book::Numbering;
use super::tokens::{control_token, escape_brackets, has_token, quote};

pub(super) const MAX_HITS: usize = 20;

pub(crate) fn render_find(text: &str, hits: &[Hit], page_url: &str, refs: &mut RefBook) -> String {
    let text = quote(text);
    let total: usize = hits.iter().map(|hit| hit.hits).sum();
    if total == 0 {
        return format!("no match for {text}\n");
    }
    let hidden: usize = hits
        .iter()
        .filter(|hit| hit.hidden)
        .map(|hit| hit.hits)
        .sum();
    let matches = if total == 1 { "match" } else { "matches" };
    let mut out = format!("{total} {matches} for {text}");
    if hidden > 0 {
        let _ = write!(out, " ({hidden} hidden)");
    }
    out.push('\n');
    let mut numbers = refs.numbering();
    let mut printed = Vec::new();
    for hit in hits.iter().take(MAX_HITS) {
        out.push_str("- ");
        if !hit.section.is_empty() {
            let section = hit
                .section
                .iter()
                .map(|part| plain(part))
                .collect::<Vec<_>>();
            let _ = write!(out, "{} | ", section.join(" > "));
        }
        if let Some(control) = hit.control.as_ref().filter(|control| has_token(control)) {
            out.push_str(&token(control, page_url, &mut numbers));
            printed.push(control);
        } else {
            out.push_str(&plain(&hit.line));
        }
        if hit.hidden {
            out.push_str(" (hidden");
            if let Some(expander) = hit.expander.as_ref().filter(|control| has_token(control)) {
                let _ = write!(out, "; expand {}", token(expander, page_url, &mut numbers));
                printed.push(expander);
            }
            out.push(')');
        }
        out.push('\n');
    }
    if hits.len() > MAX_HITS {
        let more: usize = hits[MAX_HITS..].iter().map(|hit| hit.hits).sum();
        let matches = if more == 1 { "match" } else { "matches" };
        let _ = writeln!(
            out,
            "… {more} more {matches}: tabref see --find \"<longer text>\""
        );
    }
    numbers.finish();
    for control in printed {
        refs.remember_control(control, refs.tab(), page_url, false);
    }
    out
}

fn plain(text: &str) -> String {
    escape_brackets(&squash(text))
}

fn token(control: &Control, page_url: &str, numbers: &mut Numbering<'_>) -> String {
    let number = control
        .addressable
        .then(|| numbers.number(control.id))
        .flatten();
    control_token(control, number, page_url, false).text
}
