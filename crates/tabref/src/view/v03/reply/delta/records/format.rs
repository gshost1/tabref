use tabref_core::contract::{Block, BlockKind, Item};
use tabref_page::{cut_chars, escape_line};

use super::super::super::super::ref_book::Numbering;
use super::super::super::super::tokens::{control_token, quote};

pub(super) fn text(value: &str) -> String {
    quote(&cut_chars(value, 80))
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
            |label| format!("{kind} {}", text(label)),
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
            Some(control_token(control, number, url))
        }
        Item::Text { text: value, .. } => Some(if quoted {
            text(value)
        } else {
            escape_line(&cut_chars(value, 80), false)
        }),
        Item::Block(block) if matches!(block.kind, BlockKind::Row | BlockKind::ListItem) => {
            Some(text(
                &block
                    .items
                    .iter()
                    .filter_map(flat_text)
                    .collect::<Vec<_>>()
                    .join(" | "),
            ))
        }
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
