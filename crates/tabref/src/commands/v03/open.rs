use serde_json::json;
use tabref_core::AppError;
use tabref_core::contract::redact_url;

use crate::commands::app_guard::refuse_in_app;
use crate::commands::download_folder::{choose_cap, choose_folder, clear_folder};
use crate::commands::open::{is_relative, normalize_url};
use crate::commands::open_request::OpenRequest;
use crate::commands::page_url::resolve_url;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::v03::reply::render_view_reply;
use crate::view::v03::{ViewOptions, view_data};

use super::engine_call::with_engine;
use super::report::success;
use super::state::State;

pub(super) fn run(
    session: &mut Session,
    state: &State,
    command: &str,
    url: &str,
    request: &OpenRequest,
) -> Result<Outcome, AppError> {
    let deadline = session.deadline();
    refuse_in_app(session, deadline)?;
    if let Some(dir) = &request.download_dir {
        choose_folder(session, dir)?;
    }
    if request.clear_download_dir {
        clear_folder(session);
    }
    if let Some(megabytes) = request.download_max_mb {
        choose_cap(session, megabytes)?;
    }
    let url = normalize_url(url);
    if request.new_tab {
        session.tabs()?;
    } else {
        session.tab_id()?;
    }
    let url = if is_relative(&url) {
        let base = session
            .current_url_unclaimed()?
            .ok_or_else(|| AppError::invalid_args("A relative URL needs a current tab"))?;
        resolve_url(&base, &url)
    } else {
        url
    };
    let opened = with_engine(session, |engine| {
        engine.open(&url, request.new_tab, deadline)
    });
    let order = if request.new_tab {
        Some(session.tabs())
    } else {
        None
    };
    let opened = opened.map_err(|error| redact_open_error(error, &url))?;
    let index = order
        .transpose()?
        .and_then(|tabs| tabs.iter().position(|tab| tab.target_id == opened.tab));
    let look = with_engine(session, |engine| {
        engine.look(&opened.tab, None, None, deadline)
    })
    .map_err(|error| redact_open_error(error, &url))?;
    session.use_tab(&opened.tab)?;
    let before = state.read(&opened.tab)?;
    let mut refs = state.refs(&opened.tab);
    let mut update = render_view_reply(
        &look.model,
        &ViewOptions::default(),
        &before.notes,
        &mut refs,
    );
    if let Some(index) = index {
        update.lines.insert(
            0,
            crate::view::v03::reply::new_tab_line(index, &opened.title, &opened.url),
        );
    }
    refs.remember_printed(&look.model, &update.cursor.shown.ids);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let result = success(
        state.include_json,
        command,
        update.lines.join("\n"),
        None,
        || {
            json!({
                "view": view_data(&look.model, &update.cursor.shown.ids, &refs),
                "events": &opened.events,
                "notes": &before.notes,
            })
        },
    )?;
    state.commit(&opened.tab, &before, update.cursor)?;
    Ok(result)
}

fn redact_open_error(mut error: AppError, url: &str) -> AppError {
    let reported_url = error
        .details
        .as_ref()
        .and_then(|details| details["url"].as_str())
        .unwrap_or(url);
    let safe_url = redact_url(reported_url);
    for text in std::iter::once(&mut error.message).chain(error.suggestion.iter_mut()) {
        *text = text
            .replace(reported_url, &safe_url)
            .replace(url, &redact_url(url));
    }
    if let Some(details) = error
        .details
        .as_mut()
        .filter(|details| details["url"].is_string())
    {
        details["url"] = json!(safe_url);
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_error_redacts_navigation_url() {
        let url = "https://example.test/?token=hidden&color=red#fragment";
        let error = AppError::invalid_args(format!("Navigation to {url} failed"))
            .with_details(json!({"url": url}));
        let error = redact_open_error(error, url);
        assert_eq!(
            error.message,
            "Navigation to https://example.test/?token=REDACTED&color=red failed"
        );
        assert_eq!(
            error.details.expect("navigation details")["url"],
            "https://example.test/?token=REDACTED&color=red"
        );
    }
}
