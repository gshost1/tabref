use crate::mirror::{Node, NodeId, NodeKind};
use crate::outline::{
    control_build::{control_of, dom_role, printed_ax_state, printed_input_type},
    dom_node::DomNode,
    dom_tree::DomTree,
    form_state::FormState,
    node_kind::NodeKind as OutlineKind,
};

use super::{ax::AxControl, block_kind::flat_children, replay::FrameDom};

pub(super) fn stable(url: &str, role: &str, name: &str) -> tabref_core::contract::StableKey {
    tabref_core::contract::StableKey {
        key: format!(
            "sk1:{}:{role}:{name}",
            url.split(['?', '#']).next().unwrap_or(url)
        ),
        ambiguous: true,
    }
}

pub(super) fn project_inert(
    control: crate::Control,
    id: tabref_core::contract::NodeId,
    node: &Node,
    dom: &FrameDom,
) -> tabref_core::contract::Control {
    let select = node.tag.as_deref() == Some("select");
    let options = if select {
        super::options::options(node, dom)
    } else {
        control.options
    };
    let value = if select {
        options
            .iter()
            .find(|option| option.selected)
            .map(|option| option.label.clone())
    } else {
        control.value
    };
    tabref_core::contract::Control {
        id,
        stable: stable(&dom.url, &control.role, &control.name),
        role: control.role,
        name: control.name,
        href: control.href,
        value,
        states: control.states,
        options,
        clickable: false,
        addressable: false,
    }
}

pub(super) fn states(node: &Node, parent: Option<&Node>, ax: &AxControl) -> Vec<String> {
    let expanded = node.attrs.get("aria-expanded").map(String::as_str);
    let mut states: Vec<_> = ax
        .states
        .iter()
        .filter(|state| {
            (printed_ax_state(state) || state.as_str() == "focused")
                && (state.as_str() != "expanded" || expanded == Some("true"))
        })
        .cloned()
        .collect();
    let mut add = |state: String| {
        if !states.contains(&state) {
            states.push(state);
        }
    };
    if node.tag.as_deref() == Some("input") && node.properties.checked == Some(true) {
        add("checked".into());
    }
    if node.attrs.contains_key("disabled") {
        add("disabled".into());
    }
    if expanded == Some("false")
        || node.tag.as_deref() == Some("summary")
            && parent.is_some_and(|parent| {
                parent.tag.as_deref() == Some("details") && !parent.attrs.contains_key("open")
            })
    {
        add("collapsed".into());
    }
    if node.tag.as_deref() == Some("input")
        && let Some(kind) = node.attrs.get("type")
    {
        let kind = kind.trim().to_ascii_lowercase();
        if printed_input_type(&kind) {
            add(format!("type={kind}"));
        }
    }
    states
}

pub(super) fn inert_control(
    dom: &FrameDom,
    id: NodeId,
    node: &Node,
    modal: bool,
) -> Option<crate::Control> {
    if !matches!(
        node.tag.as_deref(),
        Some("a" | "area" | "button" | "input" | "select" | "summary" | "textarea")
    ) && !node.attrs.contains_key("role")
        && !node.attrs.contains_key("contenteditable")
    {
        return None;
    }
    let mut parent = Some(id);
    while let Some(id) = parent {
        if modal
            || dom
                .nodes
                .get(&id)
                .is_some_and(|node| node.attrs.contains_key("inert"))
        {
            let root = outline_node(node, None);
            dom_role(&root)?;
            let mut tree = DomTree {
                url: dom.url.clone(),
                nodes: vec![root],
                ..DomTree::default()
            };
            populate_children(dom, node, &mut tree, 0);
            if let Some(parent) = dom.parents.get(&node.id).and_then(|id| dom.nodes.get(id)) {
                tree.nodes[0].parent = Some(tree.nodes.len());
                tree.nodes.push(outline_node(parent, None));
            }
            return control_of(&tree, 0, None);
        }
        parent = dom.parents.get(&id).copied();
    }
    None
}

fn populate_children(dom: &FrameDom, node: &Node, tree: &mut DomTree, parent: usize) {
    for id in flat_children(node) {
        if let Some(child) = dom.nodes.get(&id) {
            let index = tree.nodes.len();
            tree.nodes[parent].children.push(index);
            tree.nodes.push(outline_node(child, Some(parent)));
            populate_children(dom, child, tree, index);
        }
    }
}

fn outline_node(node: &Node, parent: Option<usize>) -> DomNode {
    let kind = match node.k {
        NodeKind::El => {
            OutlineKind::Element(node.tag.as_deref().unwrap_or_default().to_ascii_uppercase())
        }
        NodeKind::Text => OutlineKind::Text(node.text.clone().unwrap_or_default()),
        NodeKind::Shadow => OutlineKind::Document,
    };
    DomNode {
        parent,
        children: vec![],
        kind,
        backend_id: 0,
        attrs: node
            .attrs
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        layout: None,
        form: FormState {
            input_value: node.properties.value.clone(),
            checked: node.properties.checked == Some(true),
            ..FormState::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_vocabulary_matches_the_printed_outline_with_verified_focus()
    -> Result<(), serde_json::Error> {
        let mut node: Node = serde_json::from_value(serde_json::json!({
            "id": 1, "k": "el", "tag": "input", "attrs": {"aria-expanded": "true"}
        }))?;
        let mut ax = AxControl {
            role: "textfield".into(),
            name: None,
            value: None,
            states: tabref_core::contract::STATE_ORDER
                .iter()
                .map(|state| (*state).into())
                .collect(),
            clickable: false,
        };
        assert_eq!(
            states(&node, None, &ax),
            [
                "focused", "disabled", "expanded", "checked", "selected", "pressed"
            ]
        );
        node.attrs.insert("aria-expanded".into(), "false".into());
        ax.states.clear();
        for kind in [
            "date",
            "time",
            "datetime-local",
            "month",
            "week",
            "number",
            "range",
            "file",
            "password",
            "email",
            "color",
        ] {
            node.attrs.insert("type".into(), kind.into());
            assert_eq!(
                states(&node, None, &ax),
                ["collapsed".to_owned(), format!("type={kind}")]
            );
        }
        node.attrs.insert("type".into(), "search".into());
        node.attrs.insert("disabled".into(), "".into());
        node.properties.checked = Some(true);
        assert_eq!(
            states(&node, None, &ax),
            ["checked", "disabled", "collapsed"]
        );
        Ok(())
    }
}
