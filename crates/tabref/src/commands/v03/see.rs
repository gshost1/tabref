use std::path::Path;

use serde_json::json;
use tabref_core::contract::{Look, NodeId, Refusal, RefusalCode, Target};
use tabref_core::{AppError, ErrorCode, resolve_state_root, write_atomic};
use tabref_page::CapturedImage;

use crate::commands::screenshot::saved;
use crate::commands::screenshot_path::{default_out, screenshot_path};
use crate::commands::target_spec::TargetSpec;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::row_window::RowWindow as LegacyWindow;
use crate::view::v03::reply::{
    Delta, ErrorInput, ErrorText, error_json, finish_view, render_error, stale_message,
};
use crate::view::v03::{
    RefBook, RefError, RowWindow, ViewOptions, find_json, heading_root, named_section, render_find,
    render_main, render_view, section_root, view_data,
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
    let since = cursor.cursors.get(&tab).map(|cursor| cursor.version);
    let target = match scope {
        Scope::Root(target) | Scope::Text(target) => {
            Some(match super::action::target_arg(target)? {
                TargetSpec::Ref(reference) => Target::Id(resolve_ref(&refs, &tab, &reference)?),
                TargetSpec::Find(locator) => Target::Locate(locator),
            })
        }
        _ => None,
    };
    let label = match (&scope, &target) {
        (Scope::Root(raw) | Scope::Text(raw), Some(Target::Locate(locator)))
            if raw.trim_start().starts_with(['"', '\''])
                && locator.role.is_none()
                && locator.nth.is_none()
                && locator.scope.is_none() =>
        {
            locator.name.as_deref()
        }
        _ => None,
    };
    let (mut look, resolved) = with_engine(session, |engine| {
        let mut look = engine.look(&tab, None, since, deadline)?;
        let section = label.and_then(|label| {
            match engine.resolve(&tab, &Target::Block(label.to_owned()), None, deadline) {
                Err(refusal) if refusal.code == RefusalCode::LocateNotFound => {
                    heading_root(&mut look.model, label).map(Ok)
                }
                result => Some(result),
            }
        });
        let resolved = section.or_else(|| {
            target
                .as_ref()
                .map(|target| engine.resolve(&tab, target, None, deadline))
        });
        Ok((look, resolved))
    })?;
    let resolved = resolved.transpose().map_err(|refusal| {
        let id = match target {
            Some(Target::Id(id)) => Some(id),
            _ => None,
        };
        super::action::refused(
            &see_refusal(refusal),
            command,
            None,
            id,
            &look,
            &look,
            &cursor,
            &mut refs,
            state.include_json,
        )
    })?;
    let model = &mut look.model;
    let (root, main) = match scope {
        Scope::Page => (None, false),
        Scope::Main => (None, true),
        Scope::Root(_) | Scope::Text(_) => (resolved, matches!(scope, Scope::Text(_))),
        Scope::Section(label) => {
            let label = unquote(label);
            let root = match named_section(model, label) {
                Some(Ok(id)) => id,
                Some(Err(refusal)) => {
                    return Err(refusal.legacy.unwrap_or_else(|| {
                        AppError::new(ErrorCode::AmbiguousTarget, "Section label is ambiguous")
                    }));
                }
                None => section_root(model, label)?,
            };
            (Some(root), true)
        }
    };
    let render = if main { render_main } else { render_view };
    let rendered = render(model, root, options, &mut refs);
    refs.remember_printed(model, &rendered.printed);
    let update = finish_view(model, options, &cursor.notes, rendered);
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    let text = update.lines.join("\n");
    let outcome = success(state.include_json, command, text, None, || {
        json!({
            "view": view_data(model, &update.cursor.shown.ids, &refs),
            "notes": &cursor.notes,
        })
    })?;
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
    let outcome = if state.include_json {
        let envelope = find_json(command, text, &hits, &model.url, &mut refs);
        encoded(true, envelope.text().to_owned(), || envelope)?
    } else {
        Outcome::new(
            render_find(text, &hits, &model.url, &mut refs),
            serde_json::Value::Null,
        )
    };
    if let Some(error) = refs.take_error() {
        return Err(error);
    }
    Ok(outcome)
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
    success(state.include_json, command, report.text, None, move || {
        report.data
    })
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
        "stale_ref" | "cdp_node_gone" => stale_display(kind, reference, &refs),
        "ref_other_tab" => stale_display("stale_ref", reference, &refs),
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
    Some(carry_error(
        state.include_json,
        error.clone(),
        &display,
        &reply.text,
        || error_json(command, &reply, &display, None, None),
    ))
}

pub(super) fn stale_display(
    code: &str,
    reference: &str,
    refs: &RefBook,
) -> crate::view::v03::reply::ErrorDisplay {
    let old = refs.retired_token(reference);
    let mut display = ErrorInput::Code(
        code,
        ErrorText {
            message: stale_message(reference, old.as_deref()),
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

fn see_refusal(mut refusal: Refusal) -> Refusal {
    if refusal.code == RefusalCode::TargetKind
        && let Some(details) = refusal.details.as_object_mut()
    {
        details.insert("verb".to_owned(), json!("see"));
    }
    refusal
}

#[cfg(test)]
#[path = "see/target_kind_tests.rs"]
mod target_kind_tests;

#[cfg(test)]
#[path = "see/section_tests.rs"]
mod section_tests;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use tabref_core::RefStore;
    use tabref_core::contract::{Item, PageModel};

    #[test]
    fn stale_ref_uses_only_the_last_printed_control_identity() {
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/golden/0.3/reply/a11-stale-fresh.json"
        ))
        .unwrap();
        let mut model: PageModel = serde_json::from_value(fixture["before"].clone()).unwrap();
        let path =
            std::env::temp_dir().join(format!("tabref-stale-display-{}", std::process::id()));
        let store = RefStore::new(&path);
        let mut refs = RefBook::open(store.clone(), &model.tab);
        let Item::Control(control) = &mut model.body.items[0] else {
            unreachable!()
        };
        control.states = vec!["focused".to_owned(), "checked".to_owned()];
        control.value = Some("a value".to_owned());
        let id = control.id;
        let first = render_view(&model, None, &ViewOptions::default(), &mut refs);
        refs.remember_printed(&model, &first.printed);
        let reference = format!("e{}", refs.number(&model.tab, id).unwrap());
        assert_eq!(
            stale_display("stale_ref", &reference, &refs).text.message,
            format!("{reference} is gone (was [{reference} button Save])")
        );
        let Item::Control(control) = &mut model.body.items[0] else {
            unreachable!()
        };
        control.name = "Save again (checked)".to_owned();
        let latest = render_view(&model, None, &ViewOptions::default(), &mut refs);
        refs.remember_printed(&model, &latest.printed);
        let reloaded = RefBook::open(store, &model.tab);
        for code in ["stale_ref", "cdp_node_gone"] {
            let display = stale_display(code, &reference, &reloaded);
            assert_eq!(display.code, code);
            assert_eq!(
                display.text.message,
                format!("{reference} is gone (was [{reference} button Save again (checked)])")
            );
            assert!(display.show_update);
        }
        std::fs::remove_dir_all(path).unwrap();
    }
}
