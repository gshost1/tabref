use std::collections::HashSet;

use serde::Serialize;
use serde_json::{Value, json};
use tabref_core::contract::{Control, HIDDEN_VALUE, Hit, NodeId, PageModel, redact_url};

use super::find::MAX_HITS;
use super::tokens::has_token;
use super::{RefBook, Rendered};

#[derive(Serialize)]
pub(crate) struct Reply<'a> {
    version: &'static str,
    ok: bool,
    command: &'a str,
    text: String,
    data: Value,
}

impl Reply<'_> {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }
}

pub(crate) fn view_json<'a>(
    command: &'a str,
    model: &PageModel,
    rendered: &Rendered,
    refs: &RefBook,
) -> Reply<'a> {
    let view = view_data(model, &rendered.printed, refs);
    envelope(command, rendered.text.clone(), json!({ "view": view }))
}

pub(crate) fn view_data(model: &PageModel, printed: &[NodeId], refs: &RefBook) -> Value {
    let mut view = json!(model);
    view["title"] = json!(super::redact_title(&model.title, &model.url));
    view["url"] = json!(redact_url(&model.url));
    let printed: HashSet<_> = printed.iter().copied().collect();
    annotate(&mut view["body"], &printed, &model.tab, refs);
    annotate(&mut view["dialogs"], &printed, &model.tab, refs);
    project_node_ids(&mut view, |id| {
        printed
            .contains(&id)
            .then(|| refs.number(&model.tab, id))
            .flatten()
    });
    view
}

pub(crate) fn find_json<'a>(
    command: &'a str,
    text: &str,
    hits: &[Hit],
    page_url: &str,
    refs: &mut RefBook,
) -> Reply<'a> {
    let reply = super::render_find(text, hits, page_url, refs);
    let mut values = json!(hits);
    for (index, hit) in hits.iter().take(MAX_HITS).enumerate() {
        if let Some(control) = &hit.control {
            add_ref(&mut values[index]["control"], control, refs.tab(), refs);
        }
        if let Some(expander) = &hit.expander
            && hit.hidden
        {
            add_ref(&mut values[index]["expander"], expander, refs.tab(), refs);
        }
    }
    project_node_ids(&mut values, |_| None);
    envelope(command, reply, json!({ "hits": values }))
}

pub(super) fn replace_node_ids(value: &mut Value, tab: &str, refs: &RefBook) {
    project_node_ids(value, |id| refs.number(tab, id));
}

fn project_node_ids(value: &mut Value, number: impl Fn(NodeId) -> Option<u32> + Copy) {
    let reference = |id| number(NodeId(id)).map(|number| format!("e{number}"));
    match value {
        Value::Object(fields) => {
            for (key, replacement) in [
                ("id", "ref"),
                ("target", "ref"),
                ("parent", "parent_ref"),
                ("after", "after_ref"),
            ] {
                if let Some(id) = fields.get(key).and_then(Value::as_u64) {
                    fields.remove(key);
                    if let Some(reference) = reference(id) {
                        fields
                            .entry(replacement)
                            .or_insert_with(|| json!(reference));
                    }
                }
            }
            if let Some(churn) = fields.get_mut("churn").and_then(Value::as_array_mut) {
                *churn = churn
                    .iter()
                    .filter_map(|id| reference(id.as_u64()?).map(Value::String))
                    .collect();
            }
            for value in fields.values_mut() {
                project_node_ids(value, number);
            }
        }
        Value::Array(values) => {
            for value in values {
                project_node_ids(value, number);
            }
        }
        _ => {}
    }
}

pub(super) fn annotate(block: &mut Value, printed: &HashSet<NodeId>, tab: &str, refs: &RefBook) {
    let Some(items) = block["items"].as_array_mut() else {
        return;
    };
    for item in items {
        if let Some(block) = item.get_mut("block") {
            annotate(block, printed, tab, refs);
        } else if let Some(control) = item.get_mut("control") {
            mask_control(control);
            if let Some(id) = control["id"].as_u64().map(NodeId)
                && printed.contains(&id)
                && control["addressable"] == true
                && let Some(number) = refs.number(tab, id)
            {
                control["ref"] = json!(format!("e{number}"));
            }
        }
    }
}

fn add_ref(value: &mut Value, control: &Control, tab: &str, refs: &RefBook) {
    mask_control(value);
    if control.addressable
        && has_token(control)
        && let Some(number) = refs.number(tab, control.id)
    {
        value["ref"] = json!(format!("e{number}"));
    }
}

fn mask_control(control: &mut Value) {
    if control["states"].as_array().is_some_and(|states| {
        states.iter().any(|state| {
            matches!(
                state.as_str(),
                Some("type=password" | "protected" | "secure")
            )
        })
    }) && control["value"]
        .as_str()
        .is_some_and(|value| !value.is_empty())
    {
        control["value"] = json!(HIDDEN_VALUE);
    }
}

fn envelope(command: &str, mut text: String, data: Value) -> Reply<'_> {
    text.truncate(text.trim_end_matches('\n').len());
    Reply {
        version: "0.3",
        ok: true,
        command,
        text,
        data,
    }
}
