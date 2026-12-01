use std::path::Path;

use serde_json::json;
use tabref_core::contract::{Look, NodeId};
use tabref_core::{AppError, ErrorCode, resolve_state_root, write_atomic};
use tabref_page::CapturedImage;

use crate::commands::screenshot::saved;
use crate::commands::screenshot_path::{default_out, screenshot_path};
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::row_window::RowWindow as LegacyWindow;
use crate::view::v03::reply::finish_view;
use crate::view::v03::{
    RefBook, RefError, RowWindow, ViewOptions, find_json, render_main, render_view, section_root,
    view_data,
};

use super::engine_call::with_engine;
use super::report::{encoded, error, success};
use super::state::State;

pub(super) enum Scope<'a> {
    Page,
    Root(&'a str),
    Main,
    Text(&'a str),
}

pub(super) fn view(
    session: &mut Session,
    state: &State,
    command: &str,
    scope: Scope<'_>,
    options: &ViewOptions,
) -> Result<Outcome, AppError> {
    let tab = session.tab_id()?;
    let cursor = state.read(&tab)?;
    let deadline = session.deadline();
    let mut refs = state.refs(&tab);
    let (look, root, main) = with_engine(session, |engine| {
        let root = match scope {
            Scope::Root(reference) => Some(resolve_ref(&refs, &tab, reference)?),
            Scope::Text(text) if crate::session::ref_target::is_short_ref(text) => {
                Some(resolve_ref(&refs, &tab, text)?)
            }
            _ => None,
        };
        let look = engine.look(&tab, root, None, deadline)?;
        let (root, main) = match scope {
            Scope::Page | Scope::Root(_) => (root, false),
            Scope::Main => (None, true),
            Scope::Text(label) => (
                Some(match root {
                    Some(id) => id,
                    None => section_root(&look.model, label)?,
                }),
                true,
            ),
        };
        Ok((look, root, main))
    })?;
    let render = if main { render_main } else { render_view };
    let rendered = render(&look.model, root, options, &mut refs);
    let update = finish_view(&look.model, options, &cursor.notes, rendered);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let outcome = success(
        command,
        update.lines.join("\n"),
        None,
        json!({
            "view": view_data(&look.model, &update.cursor.shown.ids, &refs),
            "notes": cursor.notes,
        }),
    )?;
    state.commit(&tab, &cursor, update.cursor)?;
    Ok(outcome)
}

pub(super) fn find(
    session: &mut Session,
    state: &State,
    command: &str,
    text: &str,
    role: Option<&str>,
) -> Result<Outcome, AppError> {
    let tab = session.tab_id()?;
    let mut refs = state.refs(&tab);
    let deadline = session.deadline();
    let (hits, Look { model, .. }) = with_engine(session, |engine| {
        Ok((
            engine.search(&tab, text, role, deadline)?,
            engine.look(&tab, None, None, deadline)?,
        ))
    })?;
    let envelope = find_json(command, text, &hits, &model.url, &mut refs);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    encoded(envelope.text().to_owned(), &envelope)
}

pub(super) fn png(
    session: &mut Session,
    state: &State,
    command: &str,
    target: Option<&str>,
    out: Option<&Path>,
) -> Result<Outcome, AppError> {
    let out = match out {
        Some(out) => out.to_path_buf(),
        None => default_out(&std::env::current_dir()?),
    };
    let path = screenshot_path(&out, &resolve_state_root()?)?;
    let tab = session.tab_id()?;
    let deadline = session.deadline();
    let refs = state.refs(&tab);
    let root = target
        .map(|target| resolve_ref(&refs, &tab, target))
        .transpose()?;
    let image = with_engine(session, |engine| engine.screenshot(&tab, root, deadline))?;
    let image = CapturedImage {
        png: image.png,
        device_scale: image.device_scale,
    };
    let replaced = path.exists();
    write_atomic(&path, &image.png)?;
    let report = saved(&path, replaced, &image, target)?;
    success(command, report.text, None, report.data)
}

pub(super) fn options(all: bool, full: bool, rows: Option<&str>) -> Result<ViewOptions, AppError> {
    let rows = rows
        .map(LegacyWindow::parse)
        .transpose()?
        .map(|rows| RowWindow {
            first: rows.first,
            last: rows.last,
        });
    Ok(ViewOptions { all, full, rows })
}

pub(super) fn resolve_ref(refs: &RefBook, tab: &str, reference: &str) -> Result<NodeId, AppError> {
    refs.resolve(tab, reference).map_err(|reason| match reason {
        RefError::Malformed => error(
            "ref_malformed",
            ErrorCode::InvalidArgs,
            format!("{reference} is not a ref; refs look like e12"),
        ),
        RefError::StaleRef => error(
            "stale_ref",
            ErrorCode::StaleRef,
            format!("{reference} is not in this session"),
        )
        .with_suggestion("tabref see"),
        RefError::RefOtherTab => error(
            "ref_other_tab",
            ErrorCode::StaleRef,
            format!("{reference} belongs to another tab"),
        )
        .with_suggestion("tabref tabs"),
    })
}
