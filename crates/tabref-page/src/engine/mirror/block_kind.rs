use tabref_core::contract::{BlockKind, Item};

use crate::mirror::{Facts, Node, NodeId as DomId};

pub(super) fn push_item(items: &mut Vec<Item>, item: Item) {
    if let (Some(Item::Text { text: last, .. }), Item::Text { text, .. }) =
        (items.last_mut(), &item)
    {
        last.push_str(if last.ends_with(' ') && text.starts_with(' ') {
            &text[1..]
        } else {
            text
        });
    } else {
        items.push(item);
    }
}

pub(super) fn trim_runs(items: &mut Vec<Item>) {
    items.retain_mut(|item| {
        if let Item::Text { text, .. } = item {
            *text = text.trim().to_owned();
            return !text.is_empty();
        }
        true
    });
}
pub(super) fn flat_children(node: &Node) -> Vec<DomId> {
    if let Some(shadow) = node.shadow {
        vec![shadow]
    } else if let Some(assigned) = &node.properties.assigned {
        assigned.clone()
    } else {
        node.kids.clone()
    }
}

pub(super) fn block_kind(node: &Node, facts: Option<&Facts>) -> Option<BlockKind> {
    match node.attrs.get("role").map(String::as_str) {
        Some("dialog") => return Some(BlockKind::Dialog),
        Some("alertdialog") => return Some(BlockKind::AlertDialog),
        _ => {}
    }
    let tag = node.tag.as_deref()?;
    Some(match tag {
        "html" | "body" => return None,
        "p" => BlockKind::Paragraph,
        "h1" => BlockKind::Heading(1),
        "h2" => BlockKind::Heading(2),
        "h3" => BlockKind::Heading(3),
        "h4" => BlockKind::Heading(4),
        "h5" => BlockKind::Heading(5),
        "h6" => BlockKind::Heading(6),
        "ol" | "ul" | "dl" => BlockKind::List,
        "li" => BlockKind::ListItem,
        "table" => BlockKind::Table,
        "tr" => BlockKind::Row,
        "td" => BlockKind::Cell,
        "th" => BlockKind::HeaderCell,
        "main" | "nav" | "header" | "footer" | "aside" | "form" | "search" => {
            BlockKind::Landmark(tag.to_owned())
        }
        "dialog" => BlockKind::Dialog,
        "details" => BlockKind::Details,
        "pre" => BlockKind::Pre,
        "iframe" | "frame" => BlockKind::Frame,
        "dt" => BlockKind::Term,
        "dd" => BlockKind::Description,
        "blockquote" => BlockKind::Quote,
        _ if facts.is_some_and(|f| crate::outline::element_kind::is_block_display(&f.display)) => {
            BlockKind::Generic
        }
        _ => return None,
    })
}
