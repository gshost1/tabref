use std::collections::HashSet;

use serde_json::{Value, json};
use tabref_core::contract::{Control, Hit, NodeId, PageModel};

use super::find::MAX_HITS;
use super::tokens::has_token;
use super::{RefBook, Rendered};

pub(crate) fn view_json(
    command: &str,
    model: &PageModel,
    rendered: &Rendered,
    refs: &RefBook,
) -> Value {
    let mut view = json!(model);
    let printed: HashSet<_> = rendered.printed.iter().copied().collect();
    annotate(&mut view["body"], &printed, &model.tab, refs);
    annotate(&mut view["dialogs"], &printed, &model.tab, refs);
    envelope(command, &rendered.text, json!({ "view": view }))
}

pub(crate) fn find_json(
    command: &str,
    text: &str,
    hits: &[Hit],
    page_url: &str,
    refs: &mut RefBook,
) -> Value {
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
    envelope(command, &reply, json!({ "hits": values }))
}

fn annotate(block: &mut Value, printed: &HashSet<NodeId>, tab: &str, refs: &RefBook) {
    let Some(items) = block["items"].as_array_mut() else {
        return;
    };
    for item in items {
        if let Some(block) = item.get_mut("block") {
            annotate(block, printed, tab, refs);
        } else if let Some(control) = item.get_mut("control")
            && let Some(id) = control["id"].as_u64().map(NodeId)
            && printed.contains(&id)
            && control["addressable"] == true
            && let Some(number) = refs.number(tab, id)
        {
            control["ref"] = json!(format!("e{number}"));
        }
    }
}

fn add_ref(value: &mut Value, control: &Control, tab: &str, refs: &RefBook) {
    if control.addressable
        && has_token(control)
        && let Some(number) = refs.number(tab, control.id)
    {
        value["ref"] = json!(format!("e{number}"));
    }
}

fn envelope(command: &str, text: &str, data: Value) -> Value {
    json!({"version": "0.3", "ok": true, "command": command, "text": text, "data": data})
}
