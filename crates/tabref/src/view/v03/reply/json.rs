use std::{borrow::Cow, collections::HashSet};

use serde::Serialize;
use serde_json::{Value, json};
use tabref_core::contract::{Action, Block, Change, Control, Item, NodeId, Readback, Since};
use tabref_page::shown_value;

use super::super::{
    RefBook,
    json::{replace_node_ids, view_data},
    json_title,
    metadata::title_urls,
};
use super::page_text::secure;
use super::{ActionReply, ErrorDisplay, Reply};

#[derive(Serialize)]
pub(crate) struct ActionJson<'a> {
    version: &'static str,
    ok: bool,
    command: Cow<'a, str>,
    text: &'a str,
    digest: &'a str,
    data: ActionData<'a>,
}

#[derive(Serialize)]
struct ActionData<'a> {
    view: Value,
    outcome: Value,
    changes: Value,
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
    let mut printed = &[][..];
    if let Some((tab, cursor)) = &reply.cursor {
        if let Some(new_tab) = input
            .new_tab
            .as_ref()
            .filter(|new_tab| new_tab.tab.id == *tab)
        {
            model = &new_tab.look.model;
        }
        printed = &cursor.shown.ids;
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
    let mask_target = mask_node(outcome.target);
    if mask_target {
        match &mut outcome.readback {
            Some(Readback::Field { value }) => mask(value),
            Some(Readback::Selected { label, value }) => {
                mask_text(label);
                mask_text(value);
            }
            _ => {}
        }
    }
    let url = &input.look.model.url;
    mask_changes(&mut outcome.changes, mask_node, url);
    let mut changes = input.changes().clone();
    mask_changes(&mut changes, mask_node, url);
    let mut model_data = model.clone();
    for root in [&mut model_data.body, &mut model_data.dialogs] {
        mask_block(root, |id| secured.contains(&id));
    }
    let view = if reply.cursor.is_some() {
        view_data(&model_data, printed, refs)
    } else {
        Value::Null
    };
    let mut outcome = json!(outcome);
    if let Some(fields) = outcome.as_object_mut() {
        fields.remove("legacy");
    }
    let mut changes = if reply.cursor.is_some() {
        json!(changes)
    } else {
        Value::Null
    };
    if reply.cursor.is_none() {
        outcome["changes"] = Value::Null;
    }
    replace_node_ids(&mut outcome, &input.look.model.tab, refs);
    replace_node_ids(&mut changes, &input.look.model.tab, refs);
    ActionJson {
        version: "0.3",
        ok: true,
        command: redact_command(command, Some(input.action), mask_target),
        text: reply.text.trim_end_matches('\n'),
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

fn mask_changes(since: &mut Since, mask_node: impl Fn(NodeId) -> bool + Copy, url: &str) {
    if let Since::Changes(changes) = since {
        let (old_url, new_url) = title_urls(&changes.records, url);
        let (old_url, new_url) = (old_url.to_owned(), new_url.to_owned());
        for record in &mut changes.records {
            match record {
                Change::Title { old, new } => {
                    if json_title(old, &old_url).is_empty() {
                        old.clear();
                    }
                    if json_title(new, &new_url).is_empty() {
                        new.clear();
                    }
                }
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
    *value = shown_value(true, value);
}

#[derive(Serialize)]
pub(crate) struct ErrorJson<'a> {
    version: &'static str,
    ok: bool,
    command: Cow<'a, str>,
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
    action: Option<&Action>,
    target: Option<&Control>,
) -> ErrorJson<'a> {
    ErrorJson {
        version: "0.3",
        ok: false,
        command: redact_command(command, action, target.is_none_or(secure)),
        text: reply.text.trim_end_matches('\n'),
        digest: &reply.digest,
        error: ErrorData {
            code: &error.code,
            message: &error.text.message,
            hint: error.text.hint.as_deref(),
            details: &error.details,
        },
    }
}

fn redact_command<'a>(
    command: &'a str,
    action: Option<&Action>,
    mask_target: bool,
) -> Cow<'a, str> {
    if mask_target {
        let verb = match action {
            Some(Action::Fill { .. }) => "fill",
            Some(Action::Type { .. }) => "type",
            Some(Action::Append { .. }) => "append",
            Some(Action::Select { .. }) => "select",
            _ => return Cow::Borrowed(command),
        };
        return format!("tabref do {verb} <redacted>").into();
    }
    Cow::Borrowed(command)
}
