use std::time::Duration;

use serde_json::json;
use tabref_core::contract::{ActOptions, Action, Event, ScrollTo, Target, Word, redact_url};
use tabref_core::{AppError, ErrorCode};

use crate::cli::five::{note_step, see_step_command};
use crate::commands::app_guard::refuse_in_app;
use crate::commands::batch_step::BatchStep;
use crate::commands::do_expand::expand;
use crate::commands::do_step::split_value;
use crate::commands::open_request::OpenRequest;
use crate::commands::step_words::split_steps;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::view::v03::reply::{ErrorInput, note_receipt, notes_line};

use super::action;
use super::engine_call::with_engine;
use super::report::{StepReport, batch_failure, error, success};
use super::state::State;
use super::{open, wait};

pub(super) fn run(
    session: &mut Session,
    state: &State,
    source: Option<&str>,
    step_timeout_ms: u64,
) -> Result<Outcome, AppError> {
    let source = match source {
        Some(text) if text != "-" => text.to_owned(),
        _ => session.command_stdin()?,
    };
    let steps = expand(&split_steps(&source)?)?;
    if steps.is_empty() {
        return Err(AppError::invalid_args(
            "Pass a step or read steps from stdin",
        ));
    }
    if steps
        .iter()
        .any(|step| matches!(step.verb().as_str(), "open" | "goto"))
    {
        let deadline = session.deadline();
        refuse_in_app(session, deadline)?;
    }
    if let [step] = steps.as_slice() {
        let deadline = session
            .deadline()
            .capped(Duration::from_millis(step_timeout_ms));
        return session.with_step_deadline(deadline, |session| {
            run_step(session, state, step, true, step_timeout_ms).map_err(|error| {
                if super::report::is_formatted(&error) {
                    return error;
                }
                let command = step_command(step);
                super::see::ref_failure(session, state, &command, &error)
                    .unwrap_or_else(|| super::report::failure(&command, error, state))
            })
        });
    }
    let mut reports = Vec::with_capacity(steps.len());
    for (index, step) in steps.iter().enumerate() {
        let last = index + 1 == steps.len();
        let deadline = session
            .deadline()
            .capped(Duration::from_millis(step_timeout_ms));
        match session.with_step_deadline(deadline, |session| {
            run_step(session, state, step, last, step_timeout_ms)
        }) {
            Ok(report) => reports.push(StepReport::read(&report)?),
            Err(error) => {
                let error = super::see::ref_failure(session, state, &step_command(step), &error)
                    .unwrap_or(error);
                return Err(batch_failure(state, error, &reports, steps.len())?);
            }
        }
    }
    let mut text = Vec::new();
    for (index, report) in reports.iter().enumerate() {
        if index + 1 == steps.len() {
            text.push(report.text.as_str());
        } else if let Some(line) = report.text.lines().next() {
            text.push(line);
        }
    }
    let digest = reports.last().and_then(|report| report.digest.as_deref());
    success(
        "tabref do",
        text.join("\n"),
        digest,
        json!({"steps": reports}),
    )
}

fn run_step(
    session: &mut Session,
    state: &State,
    step: &BatchStep,
    last: bool,
    step_timeout_ms: u64,
) -> Result<Outcome, AppError> {
    if let Some(note) = note_step(&step.words) {
        let note = note.map_err(|error| AppError::invalid_args(error.to_string()))?;
        let receipt = state
            .callers
            .apply_note(&state.caller, note)?
            .map_err(|_| {
                error(
                    "note_too_long",
                    ErrorCode::InvalidArgs,
                    ErrorInput::NoteTooLong.display().text.message,
                )
            })?;
        let receipt = note_receipt(receipt.count, receipt.dropped.as_deref());
        let notes = state.callers.read(&state.caller)?.notes;
        let text = [Some(receipt.clone()), notes_line(&notes)]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        return success(
            "tabref do note",
            text.join("\n"),
            Some(&receipt),
            json!({"notes": notes}),
        );
    }
    let verb = step.verb();
    let command = step_command(step);
    let args = step.args();
    match verb.as_str() {
        "wait" | "expect" => wait::step(session, state, step, step_timeout_ms),
        "open" | "goto" => {
            let [url] = args else {
                return Err(AppError::invalid_args("open needs one URL"));
            };
            open::run(
                session,
                state,
                &format!("tabref open {}", redact_url(&url.text)),
                &url.text,
                &OpenRequest::default(),
            )
        }
        "see" => {
            let (command, _) = see_step_command(args)
                .map_err(|error| AppError::invalid_args(error.to_string()))?;
            super::read_command(session, state, &command)
        }
        "js" => {
            let expression = step
                .source
                .split_once(char::is_whitespace)
                .map_or("", |(_, expr)| expr.trim());
            eval(session, expression, true)
        }
        _ => {
            let (target, action) = action_step(session, state, step, &verb)?;
            let options = ActOptions {
                follow_late_navigation: !last
                    && matches!(verb.as_str(), "click" | "double-click" | "press"),
            };
            action::run(
                session,
                state,
                action::Call {
                    command: &command,
                    target,
                    action: &action,
                    options,
                },
            )
        }
    }
}

fn step_command(step: &BatchStep) -> String {
    match step.verb().as_str() {
        "open" | "goto" => step.args().first().map_or_else(
            || "tabref open".to_owned(),
            |url| format!("tabref open {}", redact_url(&url.text)),
        ),
        "note" => "tabref do note".to_owned(),
        "see" => "tabref see".to_owned(),
        "js" => "tabref js".to_owned(),
        _ => format!("tabref do {}", step.source),
    }
}

pub(super) fn js(session: &mut Session, expression: &str) -> Result<Outcome, AppError> {
    eval(session, expression, false)
}

fn eval(session: &mut Session, expression: &str, batch: bool) -> Result<Outcome, AppError> {
    let tab = session.tab_id()?;
    let deadline = session.deadline();
    if batch {
        super::tabs::ensure_saved_order(session, &tab)?;
        session.connection().call(
            "Target.setDiscoverTargets",
            json!({"discover": true}),
            None,
            deadline,
        )?;
    }
    let (value, opened_tab) = with_engine(session, |engine| {
        let cursor = batch.then(|| engine.events_since(&tab, 0).map_or(0, |slice| slice.cursor));
        let value = engine.eval(&tab, expression, deadline);
        let opened_tab = cursor.is_some_and(|cursor| {
            engine.events_since(&tab, cursor).is_ok_and(|slice| {
                slice
                    .events
                    .iter()
                    .any(|event| matches!(event, Event::TabOpened { .. }))
            })
        });
        Ok((value, opened_tab))
    })?;
    if opened_tab {
        let _ = session.tabs();
    }
    let value = value.map_err(|mut error| {
        if let Some(detail) = error.platform_detail.take() {
            let details = error.details.get_or_insert_with(|| json!({}));
            details["detail"] = json!(detail);
        }
        error
    })?;
    let text = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    success("tabref js", text, None, json!({"value": value}))
}

fn action_step(
    session: &mut Session,
    state: &State,
    step: &BatchStep,
    verb: &str,
) -> Result<(Target, Action), AppError> {
    let args = step.args();
    let mut target = |words| action::target(session, state, action::target_words(words)?);
    let pair = match verb {
        "fill" | "type" | "append" | "select" => {
            let (aim, text) = split_value(step)?;
            let action = match verb {
                "fill" => Action::Fill { text },
                "type" => Action::Type { text },
                "append" => Action::Append { text },
                _ => Action::Select { option: text },
            };
            (target(aim)?, action)
        }
        "click" => (target(args)?, Action::Click { count: 1 }),
        "double-click" => (target(args)?, Action::Click { count: 2 }),
        "focus" => (target(args)?, Action::Focus),
        "hover" => (target(args)?, Action::Hover),
        "check" | "uncheck" => (target(args)?, Action::SetChecked(verb == "check")),
        "press" => {
            let (key, aim) = args
                .split_first()
                .ok_or_else(|| AppError::invalid_args("press needs a key"))?;
            let aim = aim.strip_prefix(&[Word::bare("in")]).unwrap_or(aim);
            let target = if aim.is_empty() {
                Target::Page
            } else {
                target(aim)?
            };
            (
                target,
                Action::Press {
                    key: key.text.clone(),
                    in_target: !aim.is_empty(),
                },
            )
        }
        "scroll" => return scroll(session, state, args),
        "upload" => {
            let (file, aim) = args
                .split_last()
                .ok_or_else(|| AppError::invalid_args("upload needs a target and a file"))?;
            (
                target(aim)?,
                Action::Upload {
                    files: vec![std::path::absolute(&file.text)?],
                },
            )
        }
        _ => {
            return Err(AppError::invalid_args(format!(
                "'{verb}' is not a 0.3 step"
            )));
        }
    };
    Ok(pair)
}

fn scroll(
    session: &mut Session,
    state: &State,
    args: &[Word],
) -> Result<(Target, Action), AppError> {
    let mut args = args;
    let direction = args.first().map_or("down", |word| word.text.as_str());
    let Some((dx, dy)) = scroll_delta(direction, 600) else {
        let target = action::target(session, state, action::target_words(args)?)?;
        return scroll_into(target);
    };
    args = args.get(1..).unwrap_or_default();
    let target = match args {
        [] => Target::Page,
        [scope, label] if scope.is_keyword("in") && label.quoted => {
            Target::Block(label.text.clone())
        }
        words => {
            let words = words.strip_prefix(&[Word::bare("in")]).unwrap_or(words);
            action::target(session, state, action::target_words(words)?)?
        }
    };
    Ok((target, Action::Scroll(ScrollTo::By { dx, dy })))
}

pub(super) struct ScrollRequest<'a> {
    pub(super) direction: &'a str,
    pub(super) container: Option<&'a str>,
    pub(super) px: Option<u32>,
    pub(super) until: Option<&'a [String]>,
    pub(super) to_end: bool,
}

pub(super) fn scroll_command(
    session: &mut Session,
    state: &State,
    request: ScrollRequest<'_>,
) -> Result<Outcome, AppError> {
    let ScrollRequest {
        direction,
        container,
        px,
        until,
        to_end,
    } = request;
    let mut target = |text| action::target(session, state, action::target_arg(text)?);
    let (target, action) = if let Some((dx, dy)) = scroll_delta(direction, px.unwrap_or(600)) {
        let target = container
            .map(&mut target)
            .transpose()?
            .unwrap_or(Target::Page);
        let scroll = if let Some(text) = until {
            ScrollTo::Until {
                text: text.join(" "),
                dx,
                dy,
            }
        } else if to_end {
            ScrollTo::End { dx, dy }
        } else {
            ScrollTo::By { dx, dy }
        };
        (target, Action::Scroll(scroll))
    } else {
        scroll_into(target(direction)?)?
    };
    action::run(
        session,
        state,
        action::Call {
            command: "tabref do scroll",
            target,
            action: &action,
            options: ActOptions {
                follow_late_navigation: false,
            },
        },
    )
}

fn scroll_delta(direction: &str, px: u32) -> Option<(f64, f64)> {
    let px = f64::from(px);
    match direction.trim().to_ascii_lowercase().as_str() {
        "down" => Some((0.0, px)),
        "up" => Some((0.0, -px)),
        "left" => Some((-px, 0.0)),
        "right" => Some((px, 0.0)),
        _ => None,
    }
}

fn scroll_into(target: Target) -> Result<(Target, Action), AppError> {
    let Target::Id(id) = target else {
        return Err(AppError::invalid_args("scroll into view needs a ref"));
    };
    Ok((Target::Id(id), Action::Scroll(ScrollTo::Into(id))))
}
