use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Value, json};

use super::super::{RefBook, json::annotate};
use super::{ActionReply, ErrorDisplay, Reply};

#[derive(Serialize)]
pub(crate) struct ActionJson<'a> {
    version: &'static str,
    ok: bool,
    command: &'a str,
    text: &'a str,
    digest: &'a str,
    data: ActionData<'a>,
}

#[derive(Serialize)]
struct ActionData<'a> {
    view: Value,
    outcome: &'a tabref_core::contract::ActionOutcome,
    changes: &'a tabref_core::contract::Since,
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
    let mut view = json!(model);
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
            outcome: input.outcome,
            changes: &input.outcome.changes,
            events: &input.outcome.events,
            notes: input.notes,
        },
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
