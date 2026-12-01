use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Value, json};
use tabref_core::contract::{Action, ActionOutcome, Block, Change, Item, NodeId, Readback, Since};

use super::super::{RefBook, json::annotate};
use super::page_text::secure;
use super::{ActionReply, ErrorDisplay, Reply};

#[derive(Serialize)]
pub(crate) struct ActionJson<'a> {
    version: &'static str,
    ok: bool,
    command: std::borrow::Cow<'a, str>,
    text: &'a str,
    digest: &'a str,
    data: ActionData<'a>,
}

#[derive(Serialize)]
struct ActionData<'a> {
    view: Value,
    outcome: ActionOutcome,
    changes: Since,
    events: &'a [tabref_core::contract::Event],
    notes: &'a [String],
}

pub(crate) fn action_json<'a>(
    command: &'a str,
    reply: &'a Reply,
    input: &'a ActionReply<'_>,
    refs: &RefBook,
) -> ActionJson<'a> {
    let mut model = &input.look.model;
    let mut printed = HashSet::new();
    if let Some((tab, cursor)) = &reply.cursor {
        if let Some(new_tab) = input
            .new_tab
            .as_ref()
            .filter(|new_tab| new_tab.tab.id == *tab)
        {
            model = &new_tab.look.model;
        }
        printed.extend(cursor.shown.ids.iter().copied());
    }
    let mut secured = HashSet::new();
    let mut known = HashSet::new();
    for page in [Some(model), Some(&input.look.model), input.before]
        .into_iter()
        .flatten()
    {
        for root in [&page.body, &page.dialogs] {
            visit_controls(root, &mut |control| {
                known.insert(control.id);
                if secure(control) {
                    secured.insert(control.id);
                }
            });
        }
    }
    for since in [input.changes(), &input.outcome.changes] {
        if let Since::Changes(changes) = since {
            for record in &changes.records {
                match record {
                    Change::Added { item, .. }
                    | Change::Removed { item, .. }
                    | Change::Replaced { item, .. } => visit_item_controls(item, &mut |control| {
                        known.insert(control.id);
                        if secure(control) {
                            secured.insert(control.id);
                        }
                    }),
                    Change::States { id, added, removed }
                        if added.iter().chain(removed).any(|state| {
                            matches!(state.as_str(), "type=password" | "protected" | "secure")
                        }) =>
                    {
                        secured.insert(*id);
                    }
                    _ => {}
                }
            }
        }
    }
    let mask_node = |id| secured.contains(&id) || !known.contains(&id);
    let mut outcome = input.outcome.clone();
    let mut command = std::borrow::Cow::Borrowed(command);
    if mask_node(outcome.target) {
        match &mut outcome.readback {
            Some(Readback::Field { value }) => mask(value),
            Some(Readback::Selected { label, value }) => {
                mask_text(label);
                mask_text(value);
            }
            _ => {}
        }
        if let Some(verb) = match input.action {
            Action::Fill { .. } => Some("fill"),
            Action::Type { .. } => Some("type"),
            Action::Append { .. } => Some("append"),
            Action::Select { .. } => Some("select"),
            _ => None,
        } {
            command = format!("tabref do {verb} <redacted>").into();
        }
        outcome.legacy = None;
    }
    mask_changes(&mut outcome.changes, mask_node);
    let mut changes = input.changes().clone();
    mask_changes(&mut changes, mask_node);
    let mut model_data = model.clone();
    for root in [&mut model_data.body, &mut model_data.dialogs] {
        mask_block(root, |id| secured.contains(&id));
    }
    let mut view = json!(model_data);
    annotate(&mut view["body"], &printed, &model.tab, refs);
    annotate(&mut view["dialogs"], &printed, &model.tab, refs);
    ActionJson {
        version: "0.3",
        ok: true,
        command,
        text: &reply.text,
        digest: &reply.digest,
        data: ActionData {
            view,
            outcome,
            changes,
            events: &input.outcome.events,
            notes: input.notes,
        },
    }
}

fn visit_controls(block: &Block, visit: &mut impl FnMut(&tabref_core::contract::Control)) {
    for item in &block.items {
        visit_item_controls(item, visit);
    }
}

fn visit_item_controls(item: &Item, visit: &mut impl FnMut(&tabref_core::contract::Control)) {
    match item {
        Item::Control(control) => visit(control),
        Item::Block(block) => visit_controls(block, visit),
        _ => {}
    }
}

fn mask_changes(since: &mut Since, mask_node: impl Fn(NodeId) -> bool + Copy) {
    if let Since::Changes(changes) = since {
        for record in &mut changes.records {
            match record {
                Change::Value { id, old, new } if mask_node(*id) => {
                    mask(old);
                    mask(new);
                }
                Change::Added { item, .. }
                | Change::Removed { item, .. }
                | Change::Replaced { item, .. } => mask_item(item, mask_node),
                _ => {}
            }
        }
    }
}

fn mask_block(block: &mut Block, mask_node: impl Fn(NodeId) -> bool + Copy) {
    for item in &mut block.items {
        mask_item(item, mask_node);
    }
}

fn mask_item(item: &mut Item, mask_node: impl Fn(NodeId) -> bool + Copy) {
    match item {
        Item::Control(control) if mask_node(control.id) => mask(&mut control.value),
        Item::Block(block) => mask_block(block, mask_node),
        _ => {}
    }
}

fn mask(value: &mut Option<String>) {
    if let Some(value) = value {
        mask_text(value);
    }
}

fn mask_text(value: &mut String) {
    if !value.is_empty() {
        *value = "••••".to_owned();
    }
}

#[derive(Serialize)]
pub(crate) struct ErrorJson<'a> {
    version: &'static str,
    ok: bool,
    command: &'a str,
    text: &'a str,
    digest: &'a str,
    error: ErrorData<'a>,
}

#[derive(Serialize)]
struct ErrorData<'a> {
    code: &'a str,
    message: &'a str,
    hint: Option<&'a str>,
    details: &'a Value,
}

pub(crate) fn error_json<'a>(
    command: &'a str,
    reply: &'a Reply,
    error: &'a ErrorDisplay,
) -> ErrorJson<'a> {
    ErrorJson {
        version: "0.3",
        ok: false,
        command,
        text: &reply.text,
        digest: &reply.digest,
        error: ErrorData {
            code: &error.code,
            message: &error.text.message,
            hint: error.text.hint.as_deref(),
            details: &error.details,
        },
    }
}
