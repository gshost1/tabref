use std::time::Duration;

use serde_json::json;
use tabref_core::contract::{Refusal, RefusalCode, Target, WaitFor, WaitOutcome};
use tabref_core::{AppError, ErrorCode};

use crate::commands::batch_step::BatchStep;
use crate::commands::wait_condition::Condition;
use crate::commands::wait_flags::WaitFlags;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::v03::reply::finish_view;
use crate::view::v03::reply::{Delta, ErrorInput, error_json, render_error, render_wait_satisfied};
use crate::view::v03::{ViewOptions, render_view};

use super::action;
use super::engine_call::with_wait_engine;
use super::report::{carry_error, display, error, success};
use super::state::State;

pub(super) fn step(
    session: &mut Session,
    state: &State,
    step: &BatchStep,
    step_timeout_ms: u64,
) -> Result<Outcome, AppError> {
    let args = step
        .source
        .split_once(char::is_whitespace)
        .map_or("", |(_, rest)| rest.trim());
    let mut flags = WaitFlags::default();
    let mut remaining = step.args().iter();
    let use_flags = step
        .args()
        .first()
        .is_some_and(|word| !word.quoted && word.text.starts_with("--"));
    let condition = if use_flags {
        while let Some(word) = remaining.next() {
            let (flag, inline) = word
                .text
                .split_once('=')
                .map_or((word.text.as_str(), None), |(flag, value)| {
                    (flag, Some(value))
                });
            let mut arg = || {
                inline
                    .or_else(|| remaining.next().map(|word| word.text.as_str()))
                    .ok_or_else(|| AppError::invalid_args(format!("{flag} needs an argument")))
            };
            match flag {
                "--text" => flags.text = Some(arg()?),
                "--gone" => flags.gone = Some(arg()?),
                "--url" => flags.url = Some(arg()?),
                "--ref" => flags.target = Some(arg()?),
                "--state" => flags.state = Some(arg()?),
                "--idle" if inline.is_none() => flags.idle = true,
                "--download" if inline.is_none() => flags.download = true,
                _ => {
                    return Err(AppError::invalid_args(format!(
                        "Unknown wait argument {flag}"
                    )));
                }
            }
        }
        Condition::from_flags(&flags)?
    } else {
        Condition::from_words(step.args())?
    };
    run(session, state, args, condition, Some(step_timeout_ms))
}

pub(super) fn run(
    session: &mut Session,
    state: &State,
    args: &str,
    condition: Condition,
    step_timeout_ms: Option<u64>,
) -> Result<Outcome, AppError> {
    let tab = session.tab_id()?;
    let caller = state.read(&tab)?;
    let deadline = session.deadline();
    let configured_ms = deadline.timeout_ms();
    let seconds = step_timeout_ms.map_or(configured_ms, |ms| ms.min(configured_ms)) as f64 / 1000.0;
    let request = match condition.clone() {
        Condition::Text(text) => WaitFor::Text(text),
        Condition::Gone(text) => WaitFor::Gone(text),
        Condition::Url(url) => WaitFor::Url(url),
        Condition::Idle => WaitFor::Idle,
        Condition::Download => WaitFor::Download,
        Condition::Element {
            target,
            state: wanted,
            label,
        } => WaitFor::Element {
            target: action::target(
                session,
                state,
                if super::see::ref_like(&label) {
                    action::target_arg(&label)?
                } else {
                    target
                },
            )?,
            state: wanted,
        },
    };
    let command = format!("tabref do wait {args}");
    let target_id = match &request {
        WaitFor::Element {
            target: Target::Id(id),
            ..
        } => Some(*id),
        _ => None,
    };
    let mut refs = state.refs(&tab);
    let (outcome, before, look) = with_wait_engine(session, |engine| {
        let before = engine.look(&tab, None, None, deadline).ok();
        let since = before.as_ref().map(|look| look.model.version);
        let remaining = deadline.remaining();
        let wait_deadline =
            deadline.capped(remaining - remaining.min(Duration::from_millis(250)) / 2);
        let outcome = match engine.wait(&tab, request, wait_deadline) {
            Ok(outcome) => Some(outcome),
            Err(error) if error.kind() == Some("wait_timeout") => None,
            Err(error)
                if target_id.is_some()
                    && (error.code == ErrorCode::StaleRef
                        || error.kind() == Some("cdp_node_gone")) =>
            {
                let (code, name) = if error.code == ErrorCode::StaleRef {
                    (RefusalCode::StaleRef, "stale_ref")
                } else {
                    (RefusalCode::CdpNodeGone, "cdp_node_gone")
                };
                if let (Some(before), Ok(after)) =
                    (before, engine.look(&tab, None, since, deadline))
                {
                    let refusal = Refusal {
                        code,
                        details: error.details.clone().unwrap_or_default(),
                        candidates: Vec::new(),
                        legacy: Some(error),
                    };
                    return Err(action::refused(
                        &refusal,
                        &command,
                        None,
                        target_id,
                        &before,
                        &after,
                        &caller,
                        &mut refs,
                        state.include_json,
                    ));
                }
                let reference = target_id
                    .and_then(|id| refs.number(&tab, id))
                    .map_or_else(|| "the target".to_owned(), |number| format!("e{number}"));
                let display = super::see::stale_display(name, &reference, &refs);
                let reply = render_error(&display, &caller.notes, None, &mut refs);
                return Err(carry_error(
                    state.include_json,
                    error,
                    &display,
                    &reply.text,
                    || error_json(&command, &reply, &display, None, None),
                ));
            }
            Err(error) => return Err(error),
        };
        let look = if outcome.as_ref().is_some_and(held) {
            None
        } else {
            engine.look(&tab, None, since, deadline).ok()
        };
        Ok((outcome, before, look))
    })?;
    if let Some(outcome) = outcome.filter(held) {
        let reply = render_wait_satisfied(args, &caller.notes);
        return success(
            state.include_json,
            &command,
            reply.text.trim_end_matches('\n').to_owned(),
            Some(&reply.digest),
            move || {
                json!({
                    "outcome": outcome, "notes": caller.notes,
                })
            },
        );
    }
    let error = error(
        "wait_timeout",
        ErrorCode::Timeout,
        format!("Timed out waiting for {}", condition.describe()),
    );
    let display = if let Condition::Text(text) = &condition {
        ErrorInput::WaitTimeout { text, seconds }.display()
    } else {
        let mut display = display(&error);
        display.show_update = true;
        display
    };
    let start_cursor = before.as_ref().map(|before| {
        let options = ViewOptions::default();
        let mut preview = crate::view::v03::RefBook::memory(&tab, 1, Default::default());
        let rendered = render_view(&before.model, None, &options, &mut preview);
        finish_view(&before.model, &options, &[], rendered).cursor
    });
    let update = look.as_ref().or(before.as_ref()).map(|look| Delta {
        look,
        since: look.since.as_ref(),
        before: before.as_ref().map(|before| &before.model),
        cursor: start_cursor.as_ref(),
        receipt_target: None,
    });
    let reply = render_error(&display, &caller.notes, update, &mut refs);
    Err(carry_error(
        state.include_json,
        error,
        &display,
        &reply.text,
        || error_json(&command, &reply, &display, None, None),
    ))
}

fn held(outcome: &WaitOutcome) -> bool {
    match outcome {
        WaitOutcome::Text { held } | WaitOutcome::Gone { held } | WaitOutcome::Idle { held } => {
            *held
        }
        WaitOutcome::Url(url) => url.is_some(),
        WaitOutcome::Download(event) => event.is_some(),
        WaitOutcome::Element(state) => state.held,
    }
}
