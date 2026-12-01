use serde_json::json;
use tabref_core::{
    AppError, Deadline,
    contract::{Block, ElementReading, Item, NodeId, PageModel, SelectOption},
};

use crate::act::{element_call::ElementCall, remote_element::call_on_element};
use crate::mirror::{
    Node,
    password::{HIDDEN_VALUE, mask, password_role},
};
use crate::{CdpConnection, ElementToken, OutlineInput, PageSession};

use super::ax::AxControl;

pub(in crate::engine) fn password_or_unreadable(
    connection: &mut CdpConnection,
    page: &PageSession,
    token: &ElementToken,
    deadline: Deadline,
) -> bool {
    call_on_element(
        connection,
        page,
        token,
        ElementCall {
            function: r#"function() {
                return (this.localName === 'input' && this.type === 'password') ||
                    this.getAttribute?.('role')?.toLowerCase() === 'password';
            }"#,
            arguments: vec![],
        },
        deadline,
    )
    .ok()
    .and_then(|result| result.as_bool())
    .unwrap_or(true)
}

pub(super) fn read_element(
    connection: &mut CdpConnection,
    page: &PageSession,
    token: &ElementToken,
    deadline: Deadline,
) -> Result<ElementReading, AppError> {
    const SCRIPT: &str = r#"function(mask) {
        const input = this.localName === 'input';
        const checkable = input && (this.type === 'checkbox' || this.type === 'radio');
        const aria = this.getAttribute?.('aria-checked') ?? null;
        const raw = this.innerText ?? this.textContent;
        const value = this.value == null ? null : String(this.value);
        const secret = (input && this.type === 'password') ||
            this.getAttribute?.('role')?.toLowerCase() === 'password';
        return {
            value: secret && value ? mask : value,
            text: raw ? String(raw).slice(0, 10000) : null,
            checked: checkable ? this.checked : (aria === null ? null : aria === 'true'),
        };
    }"#;
    let result = call_on_element(
        connection,
        page,
        token,
        ElementCall {
            function: SCRIPT,
            arguments: vec![json!(HIDDEN_VALUE)],
        },
        deadline,
    )?;
    serde_json::from_value(result)
        .map_err(|error| tabref_cdp::transport_failed("Runtime.callFunctionOn", error.to_string()))
}

pub(super) fn matches_secret_value(
    connection: &mut CdpConnection,
    page: &PageSession,
    token: &ElementToken,
    expected: &str,
    deadline: Deadline,
) -> Result<bool, AppError> {
    call_on_element(
        connection,
        page,
        token,
        ElementCall {
            function: "function(expected) { return String(this.value ?? this.innerText ?? this.textContent ?? '') === expected; }",
            arguments: vec![json!(expected)],
        },
        deadline,
    )
    .map(|result| result.as_bool() == Some(true))
}

pub(super) fn mask_ax(node: &Node, ax: &mut AxControl) {
    if (node.is_password() || password_role(&ax.role))
        && let Some(value) = &mut ax.value
    {
        mask(value);
    }
}

pub(super) fn control_value(
    node: &Node,
    ax: &AxControl,
    options: &[SelectOption],
) -> Option<String> {
    let secret = node.is_password() || password_role(&ax.role);
    let mut value = match node.tag.as_deref() {
        Some("select") => options
            .iter()
            .find(|option| option.selected)
            .map(|option| option.label.clone()),
        Some("textarea") => node.properties.value.clone(),
        Some("input") if ax.role == "textfield" || secret => node.properties.value.clone(),
        _ => None,
    }
    .or_else(|| ax.value.clone())?;
    if secret {
        mask(&mut value);
    }
    (!value.is_empty()).then_some(value)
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
            !password_role(&control.role)
                && !control.states.iter().any(|state| state == "type=password")
        })
        .map(|control| control.id)
        .collect();
    !clear.is_empty()
        && controls(&new.body)
            .chain(controls(&new.dialogs))
            .any(|control| {
                clear.contains(&control.id)
                    && (password_role(&control.role)
                        || control.states.iter().any(|state| state == "type=password"))
            })
}

pub(in crate::engine) fn mask_capture(input: &mut OutlineInput) {
    for tree in input
        .trees
        .iter_mut()
        .chain(input.frames.values_mut().flatten())
    {
        for node in &mut tree.nodes {
            let password = node.tag() == "INPUT"
                && node
                    .attr("type")
                    .is_some_and(crate::mirror::password::password_type);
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
                    mask(value);
                }
            }
        }
    }
}
