use std::fmt::Write as _;

use crate::{Control, OutlineInput, RefLabel, TextMatch};
use tabref_core::AccessibilityNode;

pub(super) struct AxMatch<'a> {
    pub(super) reference: Option<&'a str>,
    pub(super) sources: Vec<&'a str>,
    node: &'a AccessibilityNode,
    owner: Option<&'a AccessibilityNode>,
}

impl AxMatch<'_> {
    pub(super) fn fallback(self) -> TextMatch {
        self.fallback_with_control(None)
    }

    pub(super) fn fallback_with_control(self, input: Option<&OutlineInput>) -> TextMatch {
        TextMatch {
            hits: 1,
            section: Vec::new(),
            line: describe(self.node, self.owner),
            control: input.and_then(|input| self.control(input)),
            hidden: false,
            expander: None,
        }
    }

    pub(super) fn text_match(self, input: &OutlineInput, section: Vec<String>) -> TextMatch {
        let control = self.control(input);
        TextMatch {
            hits: 1,
            section,
            line: self.sources.join(" "),
            control,
            hidden: false,
            expander: None,
        }
    }

    fn control(&self, input: &OutlineInput) -> Option<Control> {
        self.reference
            .and_then(|reference| crate::ElementToken::parse(reference).ok())
            .and_then(|token| input.refs.get(&(token.target_id, token.backend_node_id)))
            .map(label_control)
    }
}

fn label_control(label: &RefLabel) -> Control {
    Control {
        ref_text: Some(label.ref_text.clone()),
        role: label.role.clone(),
        name: label.name.clone().unwrap_or_default(),
        value: label.value.clone(),
        states: label.states.clone(),
        ..Control::default()
    }
}

pub(super) fn source_text(node: &AccessibilityNode) -> impl Iterator<Item = &str> {
    [
        node.display_name(),
        node.identity.value.as_deref(),
        node.identity.description.as_deref(),
    ]
    .into_iter()
    .flatten()
}

pub(super) fn nearest_ref<'a>(
    input: &OutlineInput,
    node: &'a AccessibilityNode,
) -> Option<&'a str> {
    let raw = node.identity.retained_object.as_deref()?;
    let token = crate::ElementToken::parse(raw).ok()?;
    input
        .refs
        .contains_key(&(token.target_id, token.backend_node_id))
        .then_some(raw)
}

pub(super) fn ax_matches<'a>(
    input: &OutlineInput,
    root: &'a AccessibilityNode,
    text: &str,
    role: Option<&str>,
) -> Vec<AxMatch<'a>> {
    fn visit<'a>(
        input: &OutlineInput,
        node: &'a AccessibilityNode,
        (reference, referenced, named): (
            Option<&'a str>,
            Option<&'a AccessibilityNode>,
            Option<&'a AccessibilityNode>,
        ),
        query: (&str, Option<&str>),
        matches: &mut Vec<AxMatch<'a>>,
    ) -> bool {
        let (needle, role) = query;
        let own_ref = nearest_ref(input, node);
        let reference = own_ref.or(reference);
        let is_referenced = own_ref.is_some() || node.ref_id.is_some();
        let child_ref = if is_referenced {
            Some(node)
        } else {
            referenced
        };
        let child_named = if node.role != "webarea" && node.display_name().is_some() {
            Some(node)
        } else {
            named
        };
        let mut descendant = false;
        for child in &node.children {
            descendant |= visit(
                input,
                child,
                (reference, child_ref, child_named),
                query,
                matches,
            );
        }
        if descendant || role.is_some_and(|role| node.role != role) {
            return descendant;
        }
        let sources: Vec<_> = source_text(node)
            .filter(|text| text.to_lowercase().contains(needle))
            .collect();
        if sources.is_empty() {
            return false;
        }
        let owner = if is_referenced {
            None
        } else {
            referenced.or(named)
        };
        matches.push(AxMatch {
            reference,
            sources,
            node,
            owner,
        });
        true
    }
    let mut matches = Vec::new();
    visit(
        input,
        root,
        (None, None, None),
        (&text.to_lowercase(), role),
        &mut matches,
    );
    matches
}

pub(super) fn describe(node: &AccessibilityNode, owner: Option<&AccessibilityNode>) -> String {
    let mut line = node_line(node, 300);
    if let Some(owner) = owner {
        let _ = write!(line, " in {}", node_line(owner, 80));
    }
    line
}

fn node_line(node: &AccessibilityNode, limit: usize) -> String {
    let mut line = String::new();
    if let Some(reference) = &node.ref_id {
        let _ = write!(line, "{reference} ");
    }
    line.push_str(if node.role == "statictext" {
        "text"
    } else {
        &node.role
    });
    let name = node.display_name();
    if let Some(name) = name {
        let _ = write!(line, " {}", quote(name, limit));
    }
    if let Some(value) = node
        .identity
        .value
        .as_deref()
        .filter(|value| Some(*value) != name)
    {
        let _ = write!(line, " value={}", quote(value, limit));
    }
    if let Some(description) = node
        .identity
        .description
        .as_deref()
        .filter(|description| Some(description.trim()) != name.map(str::trim))
    {
        let _ = write!(line, " desc={}", quote(description, limit));
    }
    if !node.presentation.states.is_empty() {
        let _ = write!(line, " [{}]", node.presentation.states.join(", "));
    }
    line
}

fn quote(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return format!("\"{}\"", crate::escape_line(text, true));
    }
    let mut kept: String = text.chars().take(limit).collect();
    kept.push_str("...");
    format!("\"{}\"", crate::escape_line(&kept, true))
}
