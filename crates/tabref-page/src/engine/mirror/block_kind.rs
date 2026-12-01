use tabref_core::contract::{BlockKind, Item};

use crate::mirror::{Facts, Node, NodeId as DomId, NodeKind};

use super::replay::FrameDom;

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
    let labelled = node
        .attrs
        .get("aria-label")
        .is_some_and(|label| !label.trim().is_empty())
        || node.attrs.contains_key("aria-labelledby");
    if labelled && (node.attrs.get("role").is_some_and(|role| role == "region") || tag == "section")
    {
        return Some(BlockKind::Landmark("region".into()));
    }
    Some(match tag {
        "html" | "body" => return None,
        "p" | "legend" => BlockKind::Paragraph,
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

pub(super) fn block_label(
    node: &Node,
    input: &super::project::Input<'_>,
    dialog: bool,
) -> Option<String> {
    label(node, input.dom).or_else(|| dialog.then(|| heading(node, input)).flatten())
}

fn heading(node: &Node, input: &super::project::Input<'_>) -> Option<String> {
    use crate::outline::text_runs::{cut_chars, squash};

    let mut pending = flat_children(node);
    pending.reverse();
    while let Some(child) = pending.pop().and_then(|id| input.dom.nodes.get(&id)) {
        if skips_label_text(child, input) {
            continue;
        }
        if matches!(
            block_kind(child, input.facts.get(&child.id)),
            Some(BlockKind::Heading(_))
        ) && input
            .facts
            .get(&child.id)
            .is_some_and(|facts| facts.visibility == "visible" && facts.display != "none")
        {
            let text = squash(&label_text(vec![child.id], input));
            if !text.is_empty() {
                return Some(cut_chars(&text, 80));
            }
        }
        pending.extend(flat_children(child).into_iter().rev());
    }
    None
}

fn label(node: &Node, dom: &FrameDom) -> Option<String> {
    use crate::outline::text_runs::{cut_chars, squash};

    let name = node
        .attrs
        .get("aria-label")
        .map(|label| squash(label))
        .filter(|label| !label.is_empty())
        .or_else(|| {
            let mut text = String::new();
            for key in node.attrs.get("aria-labelledby")?.split_whitespace() {
                if let Some(target) = dom
                    .nodes
                    .values()
                    .find(|node| node.attrs.get("id").is_some_and(|id| id == key))
                {
                    let mut stack = vec![target.id];
                    while let Some(node) = stack.pop().and_then(|id| dom.nodes.get(&id)) {
                        if node.k == NodeKind::Text {
                            text.push_str(node.text.as_deref().unwrap_or_default());
                            text.push(' ');
                        } else {
                            stack.extend(flat_children(node).into_iter().rev());
                        }
                    }
                }
            }
            Some(squash(&text)).filter(|label| !label.is_empty())
        })?;
    Some(cut_chars(&name, 80))
}

fn skips_label_text(node: &Node, input: &super::project::Input<'_>) -> bool {
    matches!(
        node.tag.as_deref(),
        Some("script" | "style" | "template" | "textarea" | "select" | "option")
    ) || node
        .attrs
        .get("aria-hidden")
        .is_some_and(|value| value == "true")
        || input.facts.get(&node.id).map_or_else(
            || node.attrs.contains_key("hidden"),
            |facts| {
                facts.display == "none"
                    || facts.content_visibility == "hidden"
                    || facts.visibility != "visible"
            },
        )
}

fn label_text(mut stack: Vec<DomId>, input: &super::project::Input<'_>) -> String {
    let mut text = String::new();
    stack.reverse();
    while let Some(node) = stack.pop().and_then(|id| input.dom.nodes.get(&id)) {
        if skips_label_text(node, input) {
            continue;
        }
        if node.tag.as_deref() == Some("br") {
            text.push(' ');
        }
        text.push_str(node.text.as_deref().unwrap_or_default());
        stack.extend(flat_children(node).into_iter().rev());
    }
    text
}

pub(super) fn control_name(
    node: &Node,
    input: &super::project::Input<'_>,
    ax: &super::ax::AxControl,
) -> String {
    if node.tag.as_deref() != Some("label") || ax.role != "group" || ax.name.is_some() {
        return ax.name.clone().unwrap_or_default();
    }
    let name = crate::outline::text_runs::squash(&label_text(flat_children(node), input));
    if name.chars().count() > 200 {
        String::new()
    } else {
        name
    }
}
