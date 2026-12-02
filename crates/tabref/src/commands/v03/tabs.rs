use serde_json::json;
use tabref_cdp::{PageTarget, activate_target};
use tabref_core::contract::{TabInfo, redact_url};
use tabref_core::{AppError, ErrorCode};

use crate::commands::app_guard::refuse_close_in_app;
use crate::commands::tabs::short_id;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::node_line::quote_text;
use crate::view::v03::{ViewOptions, json_title};

use super::engine_call::with_engine;
use super::report::success;
use super::see::{self, Scope};
use super::state::State;

pub(super) fn list(
    session: &mut Session,
    include_json: bool,
    command: &str,
) -> Result<Outcome, AppError> {
    let current = session.current_tab_unclaimed()?.map(|tab| tab.target_id);
    listed(include_json, command, &tabs(session)?, current.as_deref())
}

pub(super) fn switch(
    session: &mut Session,
    state: &State,
    command: &str,
    hint: &str,
) -> Result<Outcome, AppError> {
    let tab = select(&tabs(session)?, hint)?.id.clone();
    let deadline = session.deadline();
    activate_target(session.connection(), &tab, deadline)?;
    session.use_tab(&tab)?;
    see::view(
        session,
        state,
        command,
        Scope::Page,
        &ViewOptions::default(),
    )
}

pub(super) fn close(
    session: &mut Session,
    include_json: bool,
    command: &str,
    hint: Option<&str>,
    list: bool,
) -> Result<Outcome, AppError> {
    let deadline = session.deadline();
    refuse_close_in_app(session, deadline)?;
    let tabs_before = tabs(session)?;
    let current = session.current_tab_unclaimed()?.map(|tab| tab.target_id);
    let tab = select(&tabs_before, hint.or(current.as_deref()).unwrap_or("0"))?
        .id
        .clone();
    with_engine(session, |engine| engine.close(&tab))?;
    let mut left = tabs(session)?;
    left.retain(|entry| entry.id != tab);
    number(&mut left);
    let current = if current.as_deref() == Some(&tab) {
        session.forget_tab();
        if let Some(tab) = left.first() {
            session.use_tab(&tab.id)?;
        }
        left.first().map(|tab| tab.id.as_str())
    } else {
        current.as_deref()
    };
    let mut text = format!("closed id={}; {}", short_id(&tab), remaining(left.len()));
    let mut data = json!({"closed": tab, "tabs_left": left.len(), "current": current});
    if list {
        let (lines, tabs) = listing(&left, current);
        if !lines.is_empty() {
            text.push('\n');
            text.push_str(&lines);
        }
        data["tabs"] = tabs;
    }
    success(include_json, command, text, None, move || data)
}

pub(super) fn tabs(session: &mut Session) -> Result<Vec<TabInfo>, AppError> {
    let order = session.tabs()?;
    let deadline = session.deadline();
    let mut tabs = with_engine(session, |engine| engine.tabs(deadline))?;
    order_tabs(&order, &mut tabs);
    Ok(tabs)
}

pub(super) fn ensure_saved_order(session: &mut Session, tab: &str) -> Result<usize, AppError> {
    let saved = session.saved_tab_order();
    if saved.lines().any(|id| id.trim() == tab) {
        return Ok(saved.lines().filter(|id| !id.trim().is_empty()).count());
    }
    Ok(session.tabs()?.len())
}

fn order_tabs(order: &[PageTarget], tabs: &mut [TabInfo]) {
    tabs.sort_by_key(|tab| {
        order
            .iter()
            .position(|entry| entry.target_id == tab.id)
            .unwrap_or(usize::MAX)
    });
    number(tabs);
}

pub(super) fn number_popup(mut tab: TabInfo, order: Result<Vec<PageTarget>, AppError>) -> TabInfo {
    if let Ok(order) = order
        && let Some(index) = order.iter().position(|entry| entry.target_id == tab.id)
    {
        tab.index = index;
    }
    tab
}

fn number(tabs: &mut [TabInfo]) {
    for (index, tab) in tabs.iter_mut().enumerate() {
        tab.index = index;
    }
}

fn remaining(count: usize) -> String {
    let noun = if count == 1 { "tab" } else { "tabs" };
    format!("{count} {noun} left")
}

fn listed(
    include_json: bool,
    command: &str,
    tabs: &[TabInfo],
    current: Option<&str>,
) -> Result<Outcome, AppError> {
    let (text, values) = listing(tabs, current);
    success(
        include_json,
        command,
        text,
        None,
        move || json!({"tabs": values}),
    )
}

fn listing(tabs: &[TabInfo], current: Option<&str>) -> (String, serde_json::Value) {
    let mut lines = Vec::new();
    let mut values = Vec::new();
    for tab in tabs {
        let active = current == Some(&tab.id);
        let mark = if active { '*' } else { ' ' };
        let url = redact_url(&tab.url);
        let title = json_title(&tab.title, &tab.url);
        let shown_title = if title.is_empty() {
            "(untitled)".to_owned()
        } else {
            quote_text(title)
        };
        lines.push(format!(
            "{mark}[{}] {shown_title} {url} id={}",
            tab.index,
            short_id(&tab.id)
        ));
        values.push(json!({
            "index": tab.index, "id": tab.id, "url": url, "title": title, "current": active,
        }));
    }
    (lines.join("\n"), json!(values))
}

fn select<'a>(tabs: &'a [TabInfo], hint: &str) -> Result<&'a TabInfo, AppError> {
    let index = hint.parse::<usize>().ok();
    let hint = hint.to_ascii_lowercase();
    let mut matches = tabs.iter().filter(|tab| {
        index.map_or_else(
            || tab.id.to_ascii_lowercase().starts_with(&hint),
            |index| tab.index == index,
        )
    });
    match (matches.next(), matches.next()) {
        (Some(tab), None) => Ok(tab),
        (None, _) => Err(AppError::new(
            ErrorCode::WindowNotFound,
            format!("No tab matches {hint}"),
        )),
        _ => Err(AppError::new(
            ErrorCode::AmbiguousTarget,
            format!("More than one tab matches {hint}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tab_order::{order_text, stable_order};

    #[test]
    fn popup_uses_engine_info_when_saved_order_unavailable() {
        let tab = TabInfo {
            id: "new".into(),
            index: 3,
            title: "Popup".into(),
            url: "https://example.test/".into(),
        };
        let info = number_popup(tab.clone(), Err(AppError::invalid_args("no tab listing")));
        assert_eq!(info, tab);
    }

    #[test]
    fn saved_order_precedes_new_tabs_in_opening_order() {
        let page = |id: &str| PageTarget {
            target_id: id.into(),
            url: String::new(),
            title: String::new(),
            attached: false,
            browser_context_id: None,
        };
        let mut saved = String::from("p7");
        for listing in [
            vec!["p1", "p7"],
            vec!["p4", "p7", "p1"],
            vec!["p6", "p1", "p4", "p7"],
        ] {
            saved = order_text(&stable_order(
                listing.into_iter().map(page).collect(),
                &saved,
            ));
        }
        let order: Vec<_> = saved.lines().map(page).collect();
        let mut tabs: Vec<_> = ["p4", "p7", "p6", "p1"]
            .into_iter()
            .map(|id| TabInfo {
                id: id.into(),
                index: usize::MAX,
                url: String::new(),
                title: String::new(),
            })
            .collect();
        order_tabs(&order, &mut tabs);
        assert_eq!(
            tabs.iter()
                .map(|tab| (tab.id.as_str(), tab.index))
                .collect::<Vec<_>>(),
            [("p7", 0), ("p1", 1), ("p4", 2), ("p6", 3)]
        );
    }
}
