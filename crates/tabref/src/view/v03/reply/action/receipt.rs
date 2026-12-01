use tabref_core::contract::{Action, Control, Delivery, NodeId, PageModel, Readback, ScrollTo};

use super::super::super::{
    RefBook,
    body::{Node, find},
    tokens::{quote_value, token_without_options},
};
use super::super::page_text::secure;
use super::{ActionReply, plain};

pub(super) fn receipt(input: &ActionReply<'_>, refs: &mut RefBook) -> (String, Option<NodeId>) {
    let outcome = input.outcome;
    let model = &input.look.model;
    let mut control = find_control(model, outcome.target)
        .or_else(|| {
            input
                .before
                .and_then(|old| find_control(old, outcome.target))
        })
        .cloned();
    let mut suffix = String::new();
    let (verb, sent_to) = action_name(input.action);
    if let Some(control) = &mut control {
        if input
            .before
            .and_then(|page| find_control(page, outcome.target))
            .is_some_and(secure)
            && !secure(control)
        {
            control.states.push("secure".to_owned());
        }
        match &outcome.readback {
            Some(Readback::Field { value }) => {
                control.value.clone_from(value);
                if !secure(control)
                    && let Some(value) = value.as_deref()
                    && let Some(asked) = mismatched_text(input.action, value)
                {
                    suffix = format!("; asked {}", quote_value(asked, 80).text);
                }
            }
            Some(Readback::Selected { label, value }) => {
                control.value = Some(label.clone());
                if let Action::Select { option } = input.action
                    && !secure(control)
                    && option != label
                    && option != value
                {
                    suffix = format!("; asked {}", quote_value(option, 80).text);
                }
            }
            Some(Readback::Files { names, .. }) => {
                suffix = format!(
                    " = {}",
                    names
                        .iter()
                        .map(|name| plain(name))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            Some(Readback::Focus { focused: false }) => suffix = "; focus did not stay".to_owned(),
            _ => {}
        }
    }
    let scroll_readback = matches!(
        (&input.action, &outcome.readback),
        (Action::Scroll(_), Some(Readback::Scroll { .. }))
    );
    let token = if sent_to
        && (!scroll_readback || matches!(outcome.delivery, Delivery::Uncertain { .. }))
    {
        control
            .as_ref()
            .map(|control| target_token(control, model, refs))
    } else {
        None
    };
    let shown = token.as_ref().map(|_| outcome.target);
    let target = token.as_deref().unwrap_or("");
    let mut words = match input.action {
        Action::Press { key, .. } => {
            let key = plain(key);
            if target.is_empty() {
                format!("press {key}")
            } else {
                format!("press {key} in {target}")
            }
        }
        Action::Scroll(scroll) => {
            let direction = direction(scroll);
            if !target.is_empty() {
                format!("scroll {target}")
            } else if let Some(direction) = direction {
                format!("scroll {direction}")
            } else {
                "scroll".to_owned()
            }
        }
        _ if target.is_empty() => verb.to_owned(),
        _ => format!("{verb} {target}"),
    };
    if let Delivery::Uncertain { code, .. } = outcome.delivery {
        let code = serde_json::to_value(code)
            .ok()
            .and_then(|code| code.as_str().map(str::to_owned))
            .unwrap_or_default();
        return (
            format!("sent {words}, result unknown ({code}): tabref see before you retry"),
            shown,
        );
    }
    if let Some(Readback::Scroll {
        moved_px, at_end, ..
    }) = &outcome.readback
    {
        let movement = if *moved_px == 0 {
            "did not move".to_owned()
        } else {
            format!("moved {}px", moved_px.unsigned_abs())
        };
        let end = if *at_end { ", at end" } else { "" };
        words = format!("{words}: {movement}{end}");
    }
    (format!("ok {words}{suffix}"), shown)
}

fn action_name(action: &Action) -> (&'static str, bool) {
    match action {
        Action::Click { count: 2 } => ("double-click", true),
        Action::Click { .. } => ("click", true),
        Action::Fill { .. } => ("fill", true),
        Action::Type { .. } => ("type", true),
        Action::Append { .. } => ("append", true),
        Action::Select { .. } => ("select", true),
        Action::SetChecked(true) => ("check", true),
        Action::SetChecked(false) => ("uncheck", true),
        Action::Press { in_target, .. } => ("press", *in_target),
        Action::Focus => ("focus", true),
        Action::Hover => ("hover", true),
        Action::Scroll(_) => ("scroll", true),
        Action::Upload { .. } => ("upload", true),
    }
}

fn mismatched_text<'a>(action: &'a Action, value: &str) -> Option<&'a str> {
    match action {
        Action::Fill { text } if value != text => Some(text),
        Action::Type { text } | Action::Append { text } if !value.ends_with(text) => Some(text),
        _ => None,
    }
}

fn direction(scroll: &ScrollTo) -> Option<&str> {
    let (dx, dy) = match scroll {
        ScrollTo::By { dx, dy } | ScrollTo::Until { dx, dy, .. } | ScrollTo::End { dx, dy } => {
            (*dx, *dy)
        }
        ScrollTo::Into(_) => return None,
    };
    Some(if dx.abs() > dy.abs() {
        if dx >= 0.0 { "right" } else { "left" }
    } else if dy >= 0.0 {
        "down"
    } else {
        "up"
    })
}

fn find_control(model: &PageModel, id: NodeId) -> Option<&Control> {
    match find(&model.body, id).or_else(|| find(&model.dialogs, id)) {
        Some(Node::Control(control)) => Some(control),
        _ => None,
    }
}

fn target_token(control: &Control, model: &PageModel, refs: &mut RefBook) -> String {
    refs.select_tab(&model.tab);
    let mut numbers = refs.numbering();
    let number = if control.addressable {
        numbers.number(control.id)
    } else {
        None
    };
    numbers.finish();
    refs.remember_control(control, &model.tab);
    token_without_options(control, number, &model.url)
}
