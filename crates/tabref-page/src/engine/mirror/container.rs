use crate::mirror::{Node, NodeId as DomId, NodeKind};

use super::block_kind::flat_children;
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
    let root = scan(node, input, ScanState::shown()).state;
    let mut pending: Vec<_> = flat_children(node)
        .into_iter()
        .map(|id| (id, root))
        .collect();
    let mut seen = 0usize;
    let mut heading = false;
    let mut other = false;
    while let Some((current, parent)) = pending.pop() {
        seen += 1;
        if seen > 4_000 {
            return !summary;
        }
        let Some(inner) = input.dom.nodes.get(&current) else {
            continue;
        };
        let scan = scan(inner, input, parent);
        let nested_ref = input.ax.controls.contains_key(&inner.id);
        let nested_link = inner.tag.as_deref() == Some("a") && inner.attrs.contains_key("href");
        let structural = if summary {
            if scan.shown {
                if semantic_heading(inner) {
                    heading = true;
                    continue;
                }
                other |= matches!(inner.k, NodeKind::Text) || nested_ref || nested_link;
            }
            heading && other
        } else {
            CONTAINER_TAGS.contains(&inner.tag.as_deref().unwrap_or_default())
                || nested_ref
                || nested_link
        };
        if scan.shown && structural {
            return true;
        }
        pending.extend(flat_children(inner).into_iter().map(|id| (id, scan.state)));
    }
    if summary {
        return heading && other;
    }
    subtree_text(node, input).chars().count() > LONG_NAME
}

fn semantic_heading(node: &Node) -> bool {
    let role = node
        .attrs
        .get("role")
        .and_then(|role| role.split_whitespace().next())
        .map(str::to_ascii_lowercase);
    if role.as_deref() == Some("heading") {
        return true;
    }
    matches!(
        node.tag.as_deref(),
        Some("h1" | "h2" | "h3" | "h4" | "h5" | "h6")
    )
}

#[derive(Clone, Copy)]
struct ScanState {
    rendered: bool,
    visibility: Visibility,
}

impl ScanState {
    fn shown() -> Self {
        Self {
            rendered: true,
            visibility: Visibility::Visible,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Visibility {
    Visible,
    Hidden,
}

#[derive(Clone, Copy)]
struct Scan {
    shown: bool,
    layout: bool,
    state: ScanState,
}

fn scan(node: &Node, input: &Input<'_>, parent: ScanState) -> Scan {
    if node.k == NodeKind::Text {
        return Scan {
            shown: parent.rendered
                && parent.visibility == Visibility::Visible
                && node
                    .text
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty()),
            layout: false,
            state: parent,
        };
    }
    if node.tag.is_none() {
        return Scan {
            shown: false,
            layout: false,
            state: parent,
        };
    }
    let Some(facts) = input.facts.get(&node.id) else {
        return Scan {
            shown: false,
            layout: false,
            state: ScanState {
                rendered: false,
                visibility: parent.visibility,
            },
        };
    };
    let boxed = parent.rendered && facts.display != "none";
    let rendered = boxed && facts.content_visibility != "hidden";
    let visibility = if facts.visibility == "visible" {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    let layout = boxed && facts.display != "contents";
    let shown = boxed
        && layout
        && visibility == Visibility::Visible
        && node
            .attrs
            .get("aria-hidden")
            .is_none_or(|value| value != "true");
    Scan {
        shown,
        layout,
        state: ScanState {
            rendered,
            visibility,
        },
    }
}

fn subtree_text(node: &Node, input: &Input<'_>) -> String {
    let mut out = String::new();
    let root = scan(node, input, ScanState::shown()).state;
    let mut pending = vec![Step::Node(node.id, root)];
    let mut seen = 0usize;
    while let Some(step) = pending.pop() {
        seen += 1;
        if seen > 40_000 {
            break;
        }
        let Step::Node(current, parent) = step else {
            out.push(' ');
            continue;
        };
        let Some(node) = input.dom.nodes.get(&current) else {
            continue;
        };
        let scan = scan(node, input, parent);
        if node.k == NodeKind::Text {
            if scan.shown || parent.rendered && parent.visibility == Visibility::Visible {
                out.push_str(node.text.as_deref().unwrap_or_default());
            }
            continue;
        }
        if matches!(node.tag.as_deref(), Some("script" | "style" | "template")) {
            continue;
        }
        if boxed(node, scan) {
            pending.push(Step::Space);
        }
        pending.extend(
            flat_children(node)
                .into_iter()
                .rev()
                .map(|id| Step::Node(id, scan.state)),
        );
        if boxed(node, scan) {
            pending.push(Step::Space);
        }
    }
    crate::outline::text_runs::squash(&out)
}

fn boxed(node: &Node, scan: Scan) -> bool {
    BOX_TAGS.contains(&node.tag.as_deref().unwrap_or_default())
        || scan.layout && scan.state.rendered && scan.shown
}

enum Step {
    Node(DomId, ScanState),
    Space,
}
