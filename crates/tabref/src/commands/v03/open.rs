use serde_json::json;
use tabref_core::AppError;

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
    if !request.new_tab {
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
    let (opened, look) = with_engine(session, |engine| {
        let opened = engine.open(&url, request.new_tab, deadline)?;
        let look = engine.look(&opened.tab, None, None, deadline)?;
        Ok((opened, look))
    })?;
    session.use_tab(&opened.tab)?;
    let before = state.read(&opened.tab)?;
    let mut refs = state.refs(&opened.tab);
    let update = render_view_reply(
        &look.model,
        &ViewOptions::default(),
        &before.notes,
        &mut refs,
    );
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let result = success(
        command,
        update.lines.join("\n"),
        None,
        json!({
            "view": view_data(&look.model, &update.cursor.shown.ids, &refs),
            "events": opened.events,
            "notes": before.notes,
        }),
    )?;
    state.commit(&opened.tab, &before, update.cursor)?;
    Ok(result)
}
