use std::collections::HashMap;

use serde_json::Value;

use super::capture_strings::Strings;
use super::dom_node::DomNode;
use super::dom_tree::DomTree;
use super::form_state::FormState;
use super::node_kind::NodeKind;
use super::node_layout::NodeLayout;
use super::rare_data::RareData;
use crate::secret_memory::DocKey;
use crate::secret_value::{HIDDEN_VALUE, is_secret_field};

/// The computed styles a capture asks for, in the order its layout reports
/// them.
pub(crate) const CAPTURED_STYLES: [&str; 4] =
    ["display", "visibility", "position", "-webkit-text-security"];

/// Reads a `DOMSnapshot.captureSnapshot` reply into one tree per document.
/// Names, values and attributes are indexes into the reply's shared string
/// table; a node with no layout entry is not rendered.
pub fn parse_capture(reply: &Value, target_id: &str) -> Vec<DomTree> {
    let empty = Vec::new();
    let strings: Vec<&str> = reply
        .get("strings")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .iter()
        .map(|value| value.as_str().unwrap_or_default())
        .collect();
    let table = Strings(&strings);
    reply
        .get("documents")
        .and_then(Value::as_array)
        .unwrap_or(&empty)
        .iter()
        .map(|document| parse_document(document, &table, target_id))
        .collect()
}

fn parse_document(document: &Value, strings: &Strings<'_>, target_id: &str) -> DomTree {
    let nodes = document.get("nodes").unwrap_or(&Value::Null);
    let column = |name: &str| {
        nodes
            .get(name)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let parents = column("parentIndex");
    let types = column("nodeType");
    let names = column("nodeName");
    let values = column("nodeValue");
    let backends = column("backendNodeId");
    let attributes = column("attributes");
    let rare = RareData::read(nodes, strings);
    let layouts = read_layouts(document.get("layout").unwrap_or(&Value::Null), strings);
    let mut built: Vec<DomNode> = (0..parents.len())
        .map(|index| {
            let parent = parents
                .get(index)
                .and_then(Value::as_i64)
                .and_then(|parent| usize::try_from(parent).ok());
            let kind = match types.get(index).and_then(Value::as_i64) {
                Some(1) => NodeKind::Element(strings.text(names.get(index)).to_ascii_uppercase()),
                Some(3) => NodeKind::Text(strings.text(values.get(index))),
                Some(9) => NodeKind::Document,
                _ => NodeKind::Other,
            };
            DomNode {
                parent,
                children: Vec::new(),
                kind,
                backend_id: backends.get(index).and_then(Value::as_i64).unwrap_or(0),
                attrs: read_attributes(attributes.get(index), strings),
                layout: layouts.get(&index).map(|(layout, _)| layout.clone()),
                form: FormState {
                    text_security: layouts
                        .get(&index)
                        .and_then(|(_, security)| security.clone()),
                    ..rare.form(index)
                },
            }
        })
        .collect();
    for index in 0..built.len() {
        if let Some(parent) = built[index].parent.filter(|parent| *parent < index) {
            built[parent].children.push(index);
        }
    }
    let loader_id = document
        .get("loaderId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    hide_secret_text(DocKey::new(target_id, Some(&loader_id)), &mut built);
    DomTree {
        target_id: target_id.to_owned(),
        frame_id: strings.text(document.get("frameId")),
        loader_id,
        url: strings.text(document.get("documentURL")),
        base_url: strings.text(document.get("baseURL")),
        nodes: built,
    }
}

/// Puts [`HIDDEN_VALUE`] in place of the text a secret field holds (the
/// text of a `<textarea>` whose text is drawn masked) and of text the page
/// draws masked itself, so no view or search of the tree reads it.
fn hide_secret_text(doc: DocKey<'_>, nodes: &mut [DomNode]) {
    for index in 0..nodes.len() {
        let NodeKind::Text(text) = &nodes[index].kind else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        let in_secret = nodes[index]
            .parent
            .and_then(|parent| nodes.get(parent))
            .is_some_and(|parent| is_secret_field(doc, parent));
        if in_secret || is_secret_field(doc, &nodes[index]) {
            nodes[index].kind = NodeKind::Text(HIDDEN_VALUE.to_owned());
        }
    }
}

fn read_attributes(pairs: Option<&Value>, strings: &Strings<'_>) -> Vec<(String, String)> {
    let Some(pairs) = pairs.and_then(Value::as_array) else {
        return Vec::new();
    };
    pairs
        .chunks(2)
        .filter_map(|pair| {
            let name = strings.get(pair.first()?)?;
            let value = pair.get(1).and_then(|value| strings.get(value));
            Some((
                name.to_ascii_lowercase(),
                value.unwrap_or_default().to_owned(),
            ))
        })
        .collect()
}

fn read_layouts(
    layout: &Value,
    strings: &Strings<'_>,
) -> HashMap<usize, (NodeLayout, Option<String>)> {
    let empty = Vec::new();
    let array = |name: &str| layout.get(name).and_then(Value::as_array).unwrap_or(&empty);
    let (indexes, styles, bounds) = (array("nodeIndex"), array("styles"), array("bounds"));
    let mut layouts = HashMap::with_capacity(indexes.len());
    for (position, node) in indexes.iter().enumerate() {
        let Some(node) = node.as_u64().and_then(|node| usize::try_from(node).ok()) else {
            continue;
        };
        if layouts.contains_key(&node) {
            continue;
        }
        let style = styles.get(position).and_then(Value::as_array);
        let style_at = |slot: usize| {
            style
                .and_then(|style| style.get(slot))
                .and_then(|index| strings.get(index))
                .unwrap_or_default()
                .to_owned()
        };
        let mut rect = [0.0; 4];
        if let Some(values) = bounds.get(position).and_then(Value::as_array) {
            for (slot, value) in values.iter().take(4).enumerate() {
                rect[slot] = value.as_f64().unwrap_or(0.0);
            }
        }
        let visibility = style_at(1);
        let security = Some(style_at(3)).filter(|security| !security.is_empty());
        layouts.insert(
            node,
            (
                NodeLayout {
                    display: style_at(0),
                    position: style_at(2),
                    visible: visibility != "hidden" && visibility != "collapse",
                    bounds: rect,
                },
                security,
            ),
        );
    }
    layouts
}

#[cfg(test)]
#[path = "dom_parse_tests.rs"]
mod tests;
