use std::collections::BTreeMap;

use tabref_core::contract::{
    Action, ActionOutcome, Event, Look, NodeId, PageModel, SettleEnd, Since, TabInfo, redact_url,
};
use tabref_page::escape_line;

use super::super::tokens::{quote_label, short_address};
use super::super::{RefBook, is_untitled, redact_title};
use super::delta::full_view;
use super::{Cursor, Delta, ErrorDisplay, FullReason, RenderedUpdate, notes_line, render_delta};

mod events;
mod receipt;
#[cfg(test)]
#[path = "action_tests.rs"]
mod tests;

pub(crate) use events::DownloadDisplay;

pub(crate) struct ActionReply<'a> {
    pub(crate) action: &'a Action,
    pub(crate) outcome: &'a ActionOutcome,
    pub(crate) look: &'a Look,
    pub(crate) before: Option<&'a PageModel>,
    pub(crate) url_before: &'a str,
    pub(crate) cursor: Option<&'a Cursor>,
    pub(crate) since_cursor: Option<&'a Since>,
    pub(crate) notes: &'a [String],
    pub(crate) new_tab: Option<NewTab<'a>>,
    pub(crate) downloads: &'a BTreeMap<String, DownloadDisplay>,
}

impl ActionReply<'_> {
    pub(super) fn changes(&self) -> &Since {
        static GONE: Since = Since::Gone;
        let same_start = matches!((&self.outcome.changes, self.cursor),
            (Since::Changes(changes), Some(cursor)) if changes.from == cursor.version);
        if same_start || self.cursor.is_none() {
            &self.outcome.changes
        } else {
            self.since_cursor.unwrap_or(&GONE)
        }
    }
}

pub(crate) struct NewTab<'a> {
    pub(crate) tab: &'a TabInfo,
    pub(crate) look: &'a Look,
}

pub(crate) struct Reply {
    pub(crate) text: String,
    pub(crate) digest: String,
    pub(crate) cursor: Option<(String, Cursor)>,
}

impl Reply {
    pub(crate) fn text(
        lines: Vec<String>,
        digest: String,
        cursor: Option<(String, Cursor)>,
    ) -> Self {
        Self {
            text: format!("{}\n", lines.join("\n")),
            digest,
            cursor,
        }
    }
}

pub(crate) fn render_wait_satisfied(args: &str, notes: &[String]) -> Reply {
    let receipt = if args.is_empty() {
        "ok wait".to_owned()
    } else {
        format!("ok wait {}", plain(args))
    };
    let mut lines = vec![receipt.clone()];
    lines.extend(notes_line(notes));
    Reply::text(lines, receipt, None)
}

pub(crate) fn render_action(input: &ActionReply<'_>, refs: &mut RefBook) -> Reply {
    render_action_with_effect(input, refs, None)
}

pub(crate) fn render_action_without_view(
    input: &ActionReply<'_>,
    refs: &mut RefBook,
    closed: bool,
) -> Reply {
    let effect = if closed {
        "page changed: tab closed"
    } else {
        "page changed: view unavailable"
    };
    render_action_with_effect(input, refs, Some(effect))
}

fn render_action_with_effect(
    input: &ActionReply<'_>,
    refs: &mut RefBook,
    missing_view: Option<&str>,
) -> Reply {
    let model = &input.look.model;
    let (receipt, shown) = receipt::receipt(input, refs);
    let mut lines = vec![receipt.clone()];
    lines.extend(match input.outcome.settle.end {
        SettleEnd::Quiet | SettleEnd::Busy => None,
        SettleEnd::Capped => Some("settle: cap 5s, still changing".into()),
        SettleEnd::Deadline => Some("settle: deadline, still changing".into()),
    });
    if input.outcome.settle.near_empty {
        lines.push("note: the page was still rendering; tabref do wait --text <words you expect>, then tabref see".into());
    }
    lines.extend(events::events(&input.outcome.events, input.downloads));
    lines.extend(notes_line(input.notes));
    if let Some(effect) = missing_view {
        lines.push(effect.to_owned());
        if let Some((update, tab)) = popup_effect(input, refs) {
            lines.extend(update.lines);
            return Reply::text(
                lines,
                format!("{receipt}; {effect}"),
                Some((tab, update.cursor)),
            );
        }
        return Reply::text(lines, format!("{receipt}; {effect}"), None);
    }
    let (update, tab) = effects(input, shown, refs);
    let digest = update
        .lines
        .first()
        .and_then(|effect| effect.lines().next())
        .map_or_else(|| receipt.clone(), |effect| format!("{receipt}; {effect}"));
    lines.extend(update.lines);
    if inputs_view(model, &tab) {
        let mut cursor = update.cursor;
        if let Some(target) = shown
            && !cursor.shown.ids.contains(&target)
            && model
                .ref_order
                .iter()
                .any(|reference| reference.id == target)
        {
            cursor.shown.ids.push(target);
        }
        return Reply::text(lines, digest, Some((tab, cursor)));
    }
    Reply::text(lines, digest, Some((tab, update.cursor)))
}

fn inputs_view(model: &PageModel, tab: &str) -> bool {
    model.tab == tab
}

pub(crate) fn new_tab_line(index: usize, title: &str, url: &str) -> String {
    let title = if is_untitled(title, url) {
        "(untitled)".to_owned()
    } else {
        quote_label(title).text
    };
    format!("-> new tab {index} {title}, now the current tab")
}

fn popup_effect(input: &ActionReply<'_>, refs: &mut RefBook) -> Option<(RenderedUpdate, String)> {
    if let Some(new_tab) = &input.new_tab
        && input
            .outcome
            .events
            .iter()
            .any(|event| matches!(event, Event::TabOpened { tab, .. } if *tab == new_tab.tab.id))
    {
        let mut full = full_view(&new_tab.look.model, Some(FullReason::FirstLook), refs);
        full.lines.insert(
            0,
            new_tab_line(new_tab.tab.index, &new_tab.tab.title, &new_tab.tab.url),
        );
        return Some((full, new_tab.tab.id.clone()));
    }
    None
}

fn effects(
    input: &ActionReply<'_>,
    receipt_target: Option<NodeId>,
    refs: &mut RefBook,
) -> (RenderedUpdate, String) {
    let model = &input.look.model;
    if let Some(popup) = popup_effect(input, refs) {
        return popup;
    }
    let navigated = matches!(&input.outcome.changes, Since::Changes(changes) if changes.navigated)
        || input
            .outcome
            .events
            .iter()
            .any(|event| matches!(event, Event::Navigated { .. }));
    if navigated {
        let same = input.url_before == model.url;
        let short = short_address(input.url_before, &redact_url(&model.url)).text;
        let suffix = if same { "; page reloaded" } else { "" };
        let mut full = full_view(model, Some(FullReason::PageChanged), refs);
        full.lines.insert(
            0,
            format!(
                "-> {short} {}{suffix}",
                quote_label(&redact_title(&model.title, &model.url)).text
            ),
        );
        return (full, model.tab.clone());
    }
    let delta = Delta {
        look: input.look,
        since: Some(input.changes()),
        before: input.before,
        cursor: input.cursor,
        receipt_target,
    };
    (render_delta(delta, refs), model.tab.clone())
}

pub(crate) fn render_error(
    error: &ErrorDisplay,
    notes: &[String],
    update: Option<Delta<'_>>,
    refs: &mut RefBook,
) -> Reply {
    let mut lines = error.lines();
    lines.extend(notes_line(notes));
    if error.show_update
        && let Some(update) = update
    {
        let rendered = render_delta(update, refs);
        lines.extend(rendered.lines);
    }
    Reply::text(lines, error.digest(), None)
}

pub(super) fn plain(text: &str) -> String {
    escape_line(text, false)
}
