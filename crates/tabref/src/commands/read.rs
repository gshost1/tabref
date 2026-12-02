use serde_json::json;
use tabref_core::AppError;
use tabref_core::contract::{ElementReading, Engine};
use tabref_page::read_element;

use super::legacy_engine_call::BoundRef;
use super::target_spec::TargetSpec;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::session::ref_target::RefTarget;
use crate::view::snapshot_view::{annotate_field_read, reading_view};
use crate::view::view_request::ViewRequest;
use crate::view::view_scope::ViewScope;

const FIELD_ROLES: &[&str] = &[
    "textfield",
    "checkbox",
    "radiobutton",
    "switch",
    "slider",
    "incrementor",
];

pub(super) fn is_field(role: &str) -> bool {
    FIELD_ROLES.contains(&role)
}

/// Prints text in reading order, whole lines: the page's main content (the
/// `main` landmark with the most text, across same-origin frames), the
/// section under a heading, or one element (a select with all its
/// options). A form field reads as its text, value and checked state.
pub(crate) fn run(session: &mut Session, request: &ViewRequest) -> Result<Outcome, AppError> {
    let options = request.read_options("")?;
    let section = request.section.as_deref();
    if let Some(text) = request.root.as_deref() {
        if let Some(bound) = BoundRef::lookup(session, &TargetSpec::Ref(text.to_owned()), is_field)?
        {
            let target = bound.target().clone();
            let deadline = session.deadline();
            let reading = bound.call(session, |engine, tab, id| {
                engine.read_element(tab, id, deadline)
            })?;
            return Ok(field_outcome(session, &target, reading));
        }
        let target = session.resolve_ref(text)?;
        if is_field(&target.entry.role) {
            return read_field(session, &target);
        }
        let scope = ViewScope::Element {
            target_id: target.token.target_id.clone(),
            backend_id: target.token.backend_node_id,
        };
        return reading_view(session, &options, &scope);
    }
    let scope = match section {
        Some(heading) => ViewScope::Section(heading.to_owned()),
        None => ViewScope::Main,
    };
    reading_view(session, &options, &scope)
}

fn read_field(session: &mut Session, target: &RefTarget) -> Result<Outcome, AppError> {
    let deadline = session.deadline();
    let reading = read_element(
        session.connection(),
        &target.session,
        &target.token,
        deadline,
    )?;
    Ok(field_outcome(session, target, reading))
}

fn field_outcome(session: &mut Session, target: &RefTarget, reading: ElementReading) -> Outcome {
    let mut out = target.label();
    if let Some(value) = reading.value.as_deref() {
        out.push_str(&format!(" = \"{value}\""));
    }
    if let Some(checked) = reading.checked {
        out.push_str(if checked {
            " (checked)"
        } else {
            " (not checked)"
        });
    }
    if let Some(text) = reading
        .text
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        out.push_str(&format!("\n{text}"));
    }
    let mut report = Outcome::new(
        out,
        json!({
            "ref": target.ref_id.to_string(),
            "text": reading.text,
            "value": reading.value,
            "checked": reading.checked,
        }),
    );
    annotate_field_read(session, &mut report);
    report
}
