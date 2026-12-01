use std::sync::LazyLock;

use serde_json::json;
use tabref_core::{
    AppError, Deadline,
    contract::{Block, Item, NodeId, PageModel, SelectOption},
};

use crate::act::{element_call::ElementCall, remote_element::call_on_element};
use crate::mirror::{Node, password::password_role};
use crate::secret_value::{
    HIDDEN_VALUE, is_secret_field, reported_secret, shown_value, with_secret_facts,
};
use crate::{CdpConnection, ElementToken, OutlineInput, PageSession};

use super::ax::AxControl;

pub(in crate::engine) fn password_or_unreadable(
    connection: &mut CdpConnection,
    page: &PageSession,
    token: &ElementToken,
    deadline: Deadline,
) -> bool {
    static SCRIPT: LazyLock<String> = LazyLock::new(|| {
        with_secret_facts("function() { return {secret: (__SECRET_FACTS__)(this)}; }")
    });
    call_on_element(
        connection,
        page,
        token,
        ElementCall {
            function: &SCRIPT,
            arguments: vec![],
        },
        deadline,
    )
    .map_or(true, |result| reported_secret(&result, token))
}

pub(super) fn value_probe(
    connection: &mut CdpConnection,
    page: &PageSession,
    token: &ElementToken,
    expected: &str,
    deadline: Deadline,
) -> Result<(bool, bool), AppError> {
    static SCRIPT: LazyLock<String> = LazyLock::new(|| {
        with_secret_facts(
            r"function(expected) {
        return {
            matches: String(this.value ?? this.innerText ?? this.textContent ?? '') === expected,
            secret: (__SECRET_FACTS__)(this),
        };
    }",
        )
    });
    call_on_element(
        connection,
        page,
        token,
        ElementCall {
            function: &SCRIPT,
            arguments: vec![json!(expected)],
        },
        deadline,
    )
    .map(|result| (reported_secret(&result, token), result["matches"] == true))
}

pub(super) fn mask_ax(node: &Node, ax: &mut AxControl) {
    if (node.is_secret() || password_role(&ax.role))
        && let Some(value) = &mut ax.value
    {
        *value = shown_value(true, value);
    }
}

pub(super) fn control_value(
    node: &Node,
    ax: &AxControl,
    options: &[SelectOption],
) -> Option<String> {
    let secret = node.is_secret() || password_role(&ax.role);
    let value = match node.tag.as_deref() {
        Some("select") => options
            .iter()
            .find(|option| option.selected)
            .map(|option| option.label.clone()),
        Some("textarea") => node.properties.value.clone(),
        Some("input")
            if node
                .attrs
                .get("type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("file")) =>
        {
            node.properties
                .value
                .clone()
                .filter(|value| !value.is_empty())
        }
        Some("input") if ax.role == "textfield" || secret => node.properties.value.clone(),
        _ => None,
    }
    .or_else(|| ax.value.clone())?;
    (!value.is_empty()).then(|| shown_value(secret, &value))
}

pub(super) fn clear_to_password(old: &PageModel, new: &PageModel) -> bool {
    fn controls(block: &Block) -> impl Iterator<Item = &tabref_core::contract::Control> {
        fn visit<'a>(block: &'a Block, all: &mut Vec<&'a tabref_core::contract::Control>) {
            for item in &block.items {
                match item {
                    Item::Control(control) => all.push(control),
                    Item::Block(child) => visit(child, all),
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        visit(block, &mut all);
        all.into_iter()
    }
    let clear: std::collections::HashSet<NodeId> = controls(&old.body)
        .chain(controls(&old.dialogs))
        .filter(|control| {
            control.value.as_deref() != Some(HIDDEN_VALUE)
                && !password_role(&control.role)
                && !control.states.iter().any(|state| state == "type=password")
        })
        .map(|control| control.id)
        .collect();
    !clear.is_empty()
        && controls(&new.body)
            .chain(controls(&new.dialogs))
            .any(|control| {
                clear.contains(&control.id)
                    && (control.value.as_deref() == Some(HIDDEN_VALUE)
                        || password_role(&control.role)
                        || control.states.iter().any(|state| state == "type=password"))
            })
}

pub(in crate::engine) fn mask_capture(input: &mut OutlineInput) {
    for tree in input
        .trees
        .iter_mut()
        .chain(input.frames.values_mut().flatten())
    {
        let doc = crate::secret_memory::DocKey::new(&tree.target_id, Some(&tree.loader_id));
        for node in &mut tree.nodes {
            let password = is_secret_field(doc, node);
            let label = input
                .refs
                .get_mut(&(tree.target_id.clone(), node.backend_id));
            if password
                || label
                    .as_ref()
                    .is_some_and(|label| password_role(&label.role))
            {
                for value in node
                    .form
                    .input_value
                    .iter_mut()
                    .chain(
                        node.attrs
                            .iter_mut()
                            .filter(|(key, _)| key.eq_ignore_ascii_case("value"))
                            .map(|(_, value)| value),
                    )
                    .chain(label.and_then(|label| label.value.as_mut()))
                {
                    *value = shown_value(true, value);
                }
            }
        }
    }
}
