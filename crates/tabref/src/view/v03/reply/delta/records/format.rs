use tabref_core::contract::{Block, BlockKind, Item};
use tabref_page::{cut_chars, escape_line, squash};

use super::super::super::super::ref_book::Numbering;
use super::super::super::super::tokens::{
    escape_brackets, quote_label, quote_value, token_without_options,
};

pub(super) fn text(value: &str) -> String {
    quote_value(value, 80).text
}

pub(super) fn quoted_label(value: &str) -> String {
    quote_label(&cut_chars(&squash(value), 80)).text
}

pub(super) fn label(block: &Block) -> &str {
    block.label.as_deref().unwrap_or("")
}

pub(super) fn block_name(block: &Block) -> String {
    let kind = block_type(&block.kind);
    block
        .label
        .as_deref()
        .filter(|label| !label.is_empty())
        .map_or_else(
            || kind.to_owned(),
            |label| format!("{kind} {}", quoted_label(label)),
        )
}

pub(super) fn modal(block: &Block) -> bool {
    matches!(block.kind, BlockKind::Dialog | BlockKind::AlertDialog)
}

pub(super) fn block_type(kind: &BlockKind) -> &str {
    match kind {
        BlockKind::Generic => "group",
        BlockKind::Paragraph => "paragraph",
        BlockKind::Heading(_) => "heading",
        BlockKind::List => "list",
        BlockKind::ListItem => "item",
        BlockKind::Table => "table",
        BlockKind::Row => "row",
        BlockKind::Cell | BlockKind::HeaderCell => "cell",
        BlockKind::Landmark(kind) => kind,
        BlockKind::Dialog => "dialog",
        BlockKind::AlertDialog => "alert",
        BlockKind::Details => "details",
        BlockKind::Pre => "code",
        BlockKind::Frame => "frame",
        BlockKind::Term => "term",
        BlockKind::Description => "description",
        BlockKind::Quote => "quote",
        BlockKind::Dialogs => "dialogs",
    }
}

pub(super) fn item_text(
    item: &Item,
    quoted: bool,
    limit: usize,
    numbers: &mut Numbering<'_>,
    url: &str,
) -> Option<String> {
    match item {
        Item::Control(control) => {
            let number = if control.addressable {
                numbers.number(control.id)
            } else {
                None
            };
            let token = token_without_options(control, number, url);
            Some(if limit == 40 {
                cut_token(&token, limit)
            } else {
                token
            })
        }
        Item::Text { text: value, .. } => Some(if quoted {
            quote_value(value, limit).text
        } else {
            escape_brackets(&escape_line(&cut_chars(value, limit), false))
        }),
        Item::Block(block) if matches!(block.kind, BlockKind::Row | BlockKind::ListItem) => Some(
            quote_value(
                &block
                    .items
                    .iter()
                    .filter_map(flat_text)
                    .collect::<Vec<_>>()
                    .join(" | "),
                limit,
            )
            .text,
        ),
        Item::Block(block) => Some(block_name(block)),
        Item::Break { .. } => None,
    }
}

fn flat_text(item: &Item) -> Option<String> {
    match item {
        Item::Control(control) => Some(control.name.clone()),
        Item::Text { text, .. } => Some(text.clone()),
        Item::Block(block) => Some(
            block
                .items
                .iter()
                .filter_map(flat_text)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        Item::Break { .. } => None,
    }
}

fn cut_token(token: &str, limit: usize) -> String {
    let mut end = 0;
    let mut quoted = false;
    let mut chars = token.char_indices().peekable();
    for _ in 0..limit - 3 {
        let Some((_, ch)) = chars.next() else {
            return token.to_owned();
        };
        if ch == '\\' {
            chars.next();
        } else if ch == '"' {
            quoted = !quoted;
        }
        end = chars.peek().map_or(token.len(), |(position, _)| *position);
    }
    if chars.count() <= usize::from(!quoted) + 2 {
        return token.to_owned();
    }
    let close = if quoted { "\"]" } else { "]" };
    format!("{}…{close}", &token[..end])
}

pub(super) fn equal_content(left: &Item, right: &Item) -> bool {
    match (left, right) {
        (Item::Text { text: left, .. }, Item::Text { text: right, .. }) => left == right,
        (Item::Control(left), Item::Control(right)) => {
            left.role == right.role
                && left.name == right.name
                && left.href == right.href
                && left.value == right.value
                && left.states == right.states
                && left.options == right.options
                && left.clickable == right.clickable
                && left.addressable == right.addressable
        }
        (Item::Block(left), Item::Block(right)) => {
            left.kind == right.kind
                && left.label == right.label
                && left.rows_below == right.rows_below
                && left.items.len() == right.items.len()
                && left
                    .items
                    .iter()
                    .zip(&right.items)
                    .all(|(left, right)| equal_content(left, right))
        }
        (Item::Break { .. }, Item::Break { .. }) => true,
        _ => false,
    }
}
