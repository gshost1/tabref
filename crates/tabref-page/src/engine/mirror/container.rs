use tabref_core::contract::BlockKind;

use crate::mirror::{Node, NodeId as DomId, NodeKind};

use super::block_kind::{block_kind, flat_children};
use super::project::Input;

const CONTAINER_TAGS: &[&str] = &[
    "h1", "h2", "h3", "h4", "h5", "h6", "p", "ul", "ol", "table", "li", "article", "section",
    "button", "input", "select", "textarea",
];
const BOX_TAGS: &[&str] = &[
    "br", "p", "div", "li", "td", "th", "tr", "dt", "dd", "h1", "h2", "h3", "h4", "h5", "h6",
    "section", "article", "option",
];
const LONG_NAME: usize = 160;

pub(super) fn is_container(node: &Node, input: &Input<'_>) -> bool {
    let tag = node.tag.as_deref().unwrap_or_default();
    if matches!(tag, "input" | "select" | "textarea" | "option") {
        return false;
    }
    let summary = tag == "summary";
    let mut pending = flat_children(node);
    let mut seen = 0usize;
    let mut heading = false;
    let mut other = false;
    while let Some(current) = pending.pop() {
        seen += 1;
        if seen > 4_000 {
            return !summary;
        }
        let Some(inner) = input.dom.nodes.get(&current) else {
            continue;
        };
        let nested_ref = input.ax.controls.contains_key(&inner.id);
        let nested_link = inner.tag.as_deref() == Some("a") && inner.attrs.contains_key("href");
        let visible = shown(inner, input);
        let structural = if summary {
            if visible {
                let kind = block_kind(inner, input.facts.get(&inner.id));
                if matches!(kind, Some(BlockKind::Heading(_))) {
                    heading = true;
                    continue;
                }
                other |= matches!(inner.k, NodeKind::Text)
                    && inner
                        .text
                        .as_deref()
                        .is_some_and(|text| !text.trim().is_empty())
                    || nested_ref
                    || nested_link;
            }
            heading && other
        } else {
            CONTAINER_TAGS.contains(&inner.tag.as_deref().unwrap_or_default())
                || nested_ref
                || nested_link
        };
        if visible && structural {
            return true;
        }
        pending.extend(flat_children(inner));
    }
    if summary {
        return heading && other;
    }
    subtree_text(node, input).chars().count() > LONG_NAME
}

fn shown(node: &Node, input: &Input<'_>) -> bool {
    if node.k == NodeKind::Text {
        return node
            .text
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty());
    }
    if node
        .attrs
        .get("aria-hidden")
        .is_some_and(|value| value == "true")
    {
        return false;
    }
    input.facts.get(&node.id).map_or_else(
        || !node.attrs.contains_key("hidden"),
        |facts| {
            facts.display != "none"
                && facts.visibility == "visible"
                && facts.content_visibility != "hidden"
        },
    )
}

fn subtree_text(node: &Node, input: &Input<'_>) -> String {
    let mut out = String::new();
    let mut pending = vec![Step::Node(node.id)];
    let mut seen = 0usize;
    while let Some(step) = pending.pop() {
        seen += 1;
        if seen > 40_000 {
            break;
        }
        let Step::Node(current) = step else {
            out.push(' ');
            continue;
        };
        let Some(node) = input.dom.nodes.get(&current) else {
            continue;
        };
        if node.k == NodeKind::Text {
            out.push_str(node.text.as_deref().unwrap_or_default());
            continue;
        }
        if matches!(node.tag.as_deref(), Some("script" | "style" | "template")) {
            continue;
        }
        let boxed = boxed(node, input);
        if boxed {
            pending.push(Step::Space);
        }
        pending.extend(flat_children(node).into_iter().rev().map(Step::Node));
        if boxed {
            pending.push(Step::Space);
        }
    }
    crate::outline::text_runs::squash(&out)
}

fn boxed(node: &Node, input: &Input<'_>) -> bool {
    BOX_TAGS.contains(&node.tag.as_deref().unwrap_or_default())
        || input.facts.get(&node.id).is_some_and(|facts| {
            facts.display != "inline" && facts.display != "contents" && facts.display != "none"
        })
}

enum Step {
    Node(DomId),
    Space,
}
