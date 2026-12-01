use std::path::Path;

use serde_json::json;
use tabref_core::contract::{Block, BlockKind, Item, Look, NodeId, PageModel};
use tabref_core::{AppError, ErrorCode, resolve_state_root, write_atomic};
use tabref_page::CapturedImage;

use crate::commands::screenshot::saved;
use crate::commands::screenshot_path::{default_out, screenshot_path};
use crate::commands::target_spec::TargetSpec;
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
    let Look { mut model, .. } =
        with_engine(session, |engine| engine.look(&tab, None, None, deadline))?;
    let (root, main) = match scope {
        Scope::Page => (None, false),
        Scope::Main => (None, true),
        Scope::Root(target) | Scope::Text(target) => {
            let root = if ref_like(target.trim()) {
                let id = resolve_ref(&refs, &tab, target.trim())?;
                if !contains(&model.body, id) && !contains(&model.dialogs, id) {
                    return Err(surface_ref_error(target.trim(), RefError::StaleRef));
                }
                id
            } else {
                locate(&model, target)?
            };
            (Some(root), matches!(scope, Scope::Text(_)))
        }
        Scope::Section(label) => {
            let label = unquote(label);
            let root = match section_root(&model, label) {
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
    let rendered = render(&model, root, options, &mut refs);
    refs.remember_printed(&model, &rendered.printed, options.full);
    let update = finish_view(&model, options, &cursor.notes, rendered);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let outcome = success(
        command,
        update.lines.join("\n"),
        None,
        json!({
            "view": view_data(&model, &update.cursor.shown.ids, &refs),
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

fn locate(model: &PageModel, target: &str) -> Result<NodeId, AppError> {
    let label_error = match section_root(model, unquote(target)) {
        Ok(id) => return Ok(id),
        Err(error) if error.kind() == Some("locate_not_found") => error,
        Err(error) => return Err(error),
    };
    let TargetSpec::Find(locator) = TargetSpec::from_arg(target)? else {
        return Err(label_error);
    };
    fn controls(block: &Block) -> Box<dyn Iterator<Item = &tabref_core::contract::Control> + '_> {
        Box::new(block.items.iter().flat_map(|item| match item {
            Item::Control(control) => {
                Box::new(std::iter::once(control)) as Box<dyn Iterator<Item = _>>
            }
            Item::Block(child) => controls(child),
            _ => Box::new(std::iter::empty()),
        }))
    }
    let name = locator
        .name
        .as_deref()
        .map(tabref_page::squash)
        .map(|name| name.to_lowercase());
    let ranked = controls(&model.dialogs)
        .chain(controls(&model.body))
        .filter_map(|control| {
            if locator
                .role
                .as_ref()
                .is_some_and(|role| !control.role.eq_ignore_ascii_case(role))
            {
                return None;
            }
            let rank = if let Some(name) = &name {
                let current = tabref_page::squash(&control.name).to_lowercase();
                if current == *name {
                    0
                } else if current.starts_with(name) {
                    1
                } else if current.contains(name) {
                    2
                } else {
                    return None;
                }
            } else {
                0
            };
            Some((rank, control.id))
        })
        .collect::<Vec<_>>();
    let best = ranked.iter().map(|(rank, _)| *rank).min();
    let mut matches = ranked
        .into_iter()
        .filter(|(rank, _)| Some(*rank) == best)
        .map(|(_, id)| id);
    if let Some(nth) = locator.nth {
        return matches.nth(nth - 1).ok_or(label_error);
    }
    match (matches.next(), matches.next()) {
        (Some(id), None) => Ok(id),
        (None, _) => Err(label_error),
        _ => Err(AppError::new(
            ErrorCode::AmbiguousTarget,
            format!("more than one control matches {}", locator.describe()),
        )
        .with_details(json!({"kind":"locate_ambiguous"}))),
    }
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
    for hit in &hits {
        for control in hit
            .control
            .iter()
            .chain(hit.expander.iter().filter(|_| hit.hidden))
        {
            refs.remember_control(control, &tab, &model.url, false);
        }
    }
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
    let (look, owner) = with_engine(session, |engine| {
        let owner = if error.kind() == Some("ref_other_tab") {
            refs.owner(reference).ok().and_then(|(owner, _)| {
                engine
                    .tabs()
                    .ok()?
                    .into_iter()
                    .find(|tab| tab.id == owner)
                    .map(|tab| tab.index)
            })
        } else {
            None
        };
        Ok((
            engine
                .look(&tab, None, cursor.map(|cursor| cursor.version), deadline)
                .ok(),
            owner,
        ))
    })
    .unwrap_or_default();
    let mut display = match error.kind()? {
        "ref_malformed" => ErrorInput::MalformedRef(reference).display(),
        "ref_other_tab" => ErrorInput::Code(
            "ref_other_tab",
            ErrorText {
                message: owner.map_or_else(
                    || format!("{reference} belongs to another tab"),
                    |index| format!("{reference} belongs to tab {index}, not the current tab"),
                ),
                hint: owner.map(|index| format!("tabref tabs {index}")),
            },
        )
        .display(),
        "stale_ref" => stale_display(reference, &refs),
        _ => return None,
    };
    display.show_update = true;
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
