use std::path::Path;

use serde_json::json;
use tabref_core::contract::{Block, BlockKind, Item, Look, NodeId, Refusal, RefusalCode, Target};
use tabref_core::{AppError, ErrorCode, resolve_state_root, write_atomic};
use tabref_page::CapturedImage;

use crate::commands::screenshot::saved;
use crate::commands::screenshot_path::{default_out, screenshot_path};
use crate::commands::target_spec::TargetSpec;
use crate::daemon::caller_state::CallerState;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::row_window::RowWindow as LegacyWindow;
use crate::view::v03::reply::{
    Delta, ErrorInput, ErrorText, error_json, finish_view, render_error,
};
use crate::view::v03::{
    RefBook, RefError, RowWindow, ViewOptions, find_json, render_main, render_view, section_root,
    view_data,
};

use super::engine_call::with_engine;
use super::report::{carry_error, encoded, success};
use super::state::State;

mod locate;

pub(super) enum Scope<'a> {
    Page,
    Root(&'a str),
    Main,
    Text(&'a str),
    Section(&'a str),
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
    let since = cursor.cursors.get(&tab).map(|cursor| cursor.version);
    let mut look = with_engine(session, |engine| engine.look(&tab, None, since, deadline))?;
    let model = &mut look.model;
    let (root, main) = match scope {
        Scope::Page => (None, false),
        Scope::Main => (None, true),
        Scope::Root(target) | Scope::Text(target) => {
            let root = match super::action::target_arg(target)? {
                TargetSpec::Ref(reference) => {
                    let id = resolve_ref(&refs, &tab, &reference)?;
                    if !contains(&model.body, id) && !contains(&model.dialogs, id) {
                        return Err(surface_ref_error(&reference, RefError::StaleRef));
                    }
                    id
                }
                TargetSpec::Find(locator) => {
                    let block = (locator.role.is_none()
                        && locator.nth.is_none()
                        && locator.scope.is_none())
                    .then(|| section_root(model, unquote(target)).ok())
                    .flatten();
                    match block.map_or_else(|| locate::resolve(model, &Target::Locate(locator)), Ok)
                    {
                        Ok(id) => id,
                        Err(refusal) => {
                            return Err(refused_target(
                                refusal, command, &look, &cursor, &mut refs,
                            ));
                        }
                    }
                }
            };
            (Some(root), matches!(scope, Scope::Text(_)))
        }
        Scope::Section(label) => {
            let label = unquote(label);
            let root = match section_root(model, label) {
                Ok(id) => id,
                Err(err) if err.kind() == Some("locate_not_found") => {
                    let items = heading_range(&model.body, label)
                        .or_else(|| heading_range(&model.dialogs, label))
                        .ok_or(err)?
                        .to_vec();
                    model.body.items = items;
                    model.body.id
                }
                Err(err) => return Err(err),
            };
            (Some(root), true)
        }
    };
    let render = if main { render_main } else { render_view };
    let rendered = render(model, root, options, &mut refs);
    refs.remember_printed(model, &rendered.printed, options.full);
    let update = finish_view(model, options, &cursor.notes, rendered);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let outcome = success(
        command,
        update.lines.join("\n"),
        None,
        json!({
            "view": view_data(model, &update.cursor.shown.ids, &refs),
            "notes": cursor.notes,
        }),
    )?;
    state.commit(&tab, &cursor, update.cursor)?;
    Ok(outcome)
}

fn unquote(label: &str) -> &str {
    let label = label.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = label
            .strip_prefix(quote)
            .and_then(|text| text.strip_suffix(quote))
        {
            return inner;
        }
    }
    label
}

fn contains(block: &Block, id: NodeId) -> bool {
    block.id == id
        || block.items.iter().any(|item| {
            item.id() == id || matches!(item, Item::Block(child) if contains(child, id))
        })
}

fn heading_range<'a>(block: &'a Block, label: &str) -> Option<&'a [Item]> {
    for (index, item) in block.items.iter().enumerate() {
        let Item::Block(child) = item else { continue };
        if let BlockKind::Heading(level) = child.kind {
            let text = child
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Text { text, .. } => Some(text.as_str()),
                    Item::Control(control) => Some(control.name.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            if child.label.as_deref() == Some(label) || tabref_page::squash(&text) == label {
                let tail = &block.items[index + 1..];
                let count = tail.iter().take_while(|item| !matches!(item, Item::Block(block) if matches!(block.kind, BlockKind::Heading(next) if next <= level))).count();
                return Some(&block.items[index..=index + count]);
            }
        }
        if let Some(range) = heading_range(child, label) {
            return Some(range);
        }
    }
    None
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
    refs.resolve(tab, reference)
        .map_err(|reason| surface_ref_error(reference, reason))
}

fn surface_ref_error(reference: &str, reason: RefError) -> AppError {
    let kind = if reason == RefError::Malformed {
        ErrorCode::InvalidArgs
    } else {
        ErrorCode::StaleRef
    };
    AppError::new(kind, reference)
        .with_details(json!({"kind": reason.to_string(), "surface_ref": reference}))
}

pub(super) fn ref_failure(
    session: &mut Session,
    state: &State,
    command: &str,
    error: &AppError,
) -> Option<AppError> {
    let reference = error.details.as_ref()?.get("surface_ref")?.as_str()?;
    let tab = session.tab_id().ok()?;
    let caller = state.read(&tab).ok()?;
    let mut refs = state.refs(&tab);
    let cursor = caller.cursors.get(&tab);
    let deadline = session.deadline();
    let kind = error.kind()?;
    let owner = if kind == "ref_other_tab" {
        let (owner, _) = refs.owner(reference).ok()?;
        super::tabs::tabs(session)
            .ok()?
            .into_iter()
            .find(|tab| tab.id == owner)
    } else {
        None
    };
    let display = match kind {
        "ref_malformed" => ErrorInput::MalformedRef(reference).display(),
        "ref_other_tab" if owner.is_some() => {
            let index = owner?.index;
            let mut display = ErrorInput::Code(
                "ref_other_tab",
                ErrorText {
                    message: format!("{reference} belongs to tab {index}, not the current tab"),
                    hint: Some(format!("tabref tabs {index}")),
                },
            )
            .display();
            display.show_update = true;
            display
        }
        "stale_ref" | "ref_other_tab" => stale_display(reference, &refs),
        _ => return None,
    };
    let look = if display.show_update {
        with_engine(session, |engine| {
            engine.look(&tab, None, cursor.map(|cursor| cursor.version), deadline)
        })
        .ok()
    } else {
        None
    };
    let update = look.as_ref().map(|look| Delta {
        look,
        since: look.since.as_ref(),
        before: None,
        cursor,
        receipt_target: None,
    });
    let reply = render_error(&display, &caller.notes, update, &mut refs);
    let envelope = error_json(command, &reply, &display, None, None);
    Some(carry_error(error.clone(), &display, &reply.text, &envelope))
}

pub(super) fn stale_display(
    reference: &str,
    refs: &RefBook,
) -> crate::view::v03::reply::ErrorDisplay {
    let mut message = format!("{reference} is gone");
    if let Some(token) = refs.printed_token(reference) {
        message.push_str(&format!(" (was {token})"));
    }
    let mut display = ErrorInput::Code(
        "stale_ref",
        ErrorText {
            message,
            hint: None,
        },
    )
    .display();
    display.show_update = true;
    display
}

pub(super) fn ref_like(text: &str) -> bool {
    text.strip_prefix('e')
        .and_then(|tail| tail.as_bytes().first())
        .is_some_and(u8::is_ascii_digit)
        || crate::commands::target_spec::looks_like_ref(text)
}

fn refused_target(
    mut refusal: Refusal,
    command: &str,
    look: &Look,
    caller: &CallerState,
    refs: &mut RefBook,
) -> AppError {
    if refusal.code == RefusalCode::TargetKind
        && let Some(details) = refusal.details.as_object_mut()
    {
        details.insert("verb".to_owned(), json!("see"));
    }
    super::action::refused(&refusal, command, None, None, look, look, caller, refs)
}

#[cfg(test)]
#[path = "see/target_kind_tests.rs"]
mod target_kind_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use tabref_core::RefStore;
    use tabref_core::contract::PageModel;

    #[test]
    fn stale_ref_uses_the_last_printed_token_from_the_ref_book() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/golden/0.3/reply/a11-stale-fresh.json"
        ))
        .unwrap();
        let mut model: PageModel = serde_json::from_value(fixture["before"].clone()).unwrap();
        let path =
            std::env::temp_dir().join(format!("tabref-stale-display-{}", std::process::id()));
        let store = RefStore::new(&path);
        let mut refs = RefBook::open(store.clone(), &model.tab);
        let first = render_view(&model, None, &ViewOptions::default(), &mut refs);
        refs.remember_printed(&model, &first.printed, false);
        let Item::Control(control) = &mut model.body.items[0] else {
            unreachable!()
        };
        let reference = format!("e{}", refs.number(&model.tab, control.id).unwrap());
        assert_eq!(
            stale_display(&reference, &refs).text.message,
            format!("{reference} is gone (was [{reference} button Save])")
        );
        control.name = "Save again".to_owned();
        let latest = render_view(&model, None, &ViewOptions::default(), &mut refs);
        refs.remember_printed(&model, &latest.printed, false);
        let reloaded = RefBook::open(store, &model.tab);
        let display = stale_display(&reference, &reloaded);
        assert_eq!(
            display.text.message,
            format!("{reference} is gone (was [{reference} button Save again])")
        );
        assert!(display.show_update);
        std::fs::remove_dir_all(path).unwrap();
    }
}
