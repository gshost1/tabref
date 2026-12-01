use std::time::Duration;

use serde_json::json;
use tabref_cdp::{is_protocol_error, is_target_gone, wait_for_load};
use tabref_core::contract::legacy::{LegacyLate, LegacyReadback};
use tabref_core::contract::{ActOptions, Action, Delivery, Engine, Target};
use tabref_core::{AppError, Deadline};
use tabref_page::Word;

use super::acted::Acted;
use super::action_report::full_report;
use super::batch_step::BatchStep;
use super::do_step::split_value;
use super::download_folder::state_name;
use super::legacy_engine_call::BoundRef;
use super::legacy_receipt::{checked, focus, pointer_data, watched_receipt};
use super::target_spec::{TargetSpec, looks_like_ref};
use crate::cli::command::Command;
use crate::output::outcome::Outcome;
use crate::session::Session;
use crate::session::action_watch::after_delivery;

pub(super) fn run(session: &mut Session, command: &Command) -> Result<Option<Outcome>, AppError> {
    let (verb, aim, action) = match command {
        Command::Click { target } => ("click", target, Action::Click { count: 1 }),
        Command::DoubleClick { target } => ("double-click", target, Action::Click { count: 2 }),
        Command::Hover { target } => ("hover", target, Action::Hover),
        Command::Press {
            key,
            target: Some(target),
        } => (
            "press",
            target,
            Action::Press {
                key: key.clone(),
                in_target: true,
            },
        ),
        Command::Fill { target, text } => ("fill", target, Action::Fill { text: text.clone() }),
        Command::Type { target, text } => ("type", target, Action::Type { text: text.clone() }),
        Command::Select { target, option } => (
            "select",
            target,
            Action::Select {
                option: option.clone(),
            },
        ),
        Command::Check { target } => ("check", target, Action::SetChecked(true)),
        Command::Uncheck { target } => ("uncheck", target, Action::SetChecked(false)),
        Command::Focus { target } => ("focus", target, Action::Focus),
        _ => return Ok(None),
    };
    let spec = TargetSpec::from_arg(aim)?;
    let deadline = session.deadline();
    let options = ActOptions {
        follow_late_navigation: false,
    };
    act(session, &spec, (verb, action), options, deadline)?
        .map(|(acted, _)| full_report(session, acted))
        .transpose()
}

pub(super) fn step(
    session: &mut Session,
    step: &BatchStep,
    options: ActOptions,
    deadline: Deadline,
) -> Result<Option<(Acted, Option<LegacyLate>)>, AppError> {
    let args = step.args();
    let (verb, aim, action) = match step.verb().as_str() {
        "click" => ("click", args, Action::Click { count: 1 }),
        "double-click" => ("double-click", args, Action::Click { count: 2 }),
        "hover" => ("hover", args, Action::Hover),
        "focus" => ("focus", args, Action::Focus),
        "check" => ("check", args, Action::SetChecked(true)),
        "uncheck" => ("uncheck", args, Action::SetChecked(false)),
        "press" => {
            let Some((key, aim)) = args.split_first() else {
                return Ok(None);
            };
            (
                "press",
                aim.strip_prefix(&[Word::bare("in")]).unwrap_or(aim),
                Action::Press {
                    key: key.text.clone(),
                    in_target: true,
                },
            )
        }
        "fill" | "type" | "select" => {
            let (aim, value) = split_value(step)?;
            match step.verb().as_str() {
                "fill" => ("fill", aim, Action::Fill { text: value }),
                "type" => ("type", aim, Action::Type { text: value }),
                _ => ("select", aim, Action::Select { option: value }),
            }
        }
        _ => return Ok(None),
    };
    if let [word] = aim
        && !word.quoted
        && looks_like_ref(&word.text)
    {
        act(
            session,
            &TargetSpec::Ref(word.text.clone()),
            (verb, action),
            options,
            deadline,
        )
    } else {
        Ok(None)
    }
}

fn act(
    session: &mut Session,
    spec: &TargetSpec,
    (verb, action): (&'static str, Action),
    options: ActOptions,
    deadline: Deadline,
) -> Result<Option<(Acted, Option<LegacyLate>)>, AppError> {
    if session.launched_by_tabref()
        || session
            .store()
            .read_state(&state_name(session, "download-dir"))
            .is_some()
    {
        return Ok(None);
    }
    let Some(bound) = BoundRef::lookup(session, spec, |_| true)? else {
        return Ok(None);
    };
    if bound.target().token.target_id != bound.target().tab_id {
        return Ok(None);
    }
    let label = bound.label();
    let opener = bound.target().session.clone();
    let launched = session.launched_by_tabref();
    let (mut report, verified) = bound.call(session, |engine, tab, id| {
        let outcome = engine
            .act(tab, Target::Id(id), action.clone(), options, deadline)
            .map_err(|refusal| {
                refusal
                    .legacy
                    .unwrap_or_else(|| AppError::internal("Legacy action refused without an error"))
            })?;
        let mut report = outcome
            .legacy
            .ok_or_else(|| AppError::internal("Legacy action returned no receipt"))?;
        if let Some(error) = report.error.take() {
            return Err(error);
        }
        Ok((
            report,
            matches!(outcome.delivery, Delivery::Delivered { verified: true }),
        ))
    })?;
    let no_op = report
        .checked
        .as_ref()
        .is_some_and(|checked| checked.already);
    let receipt = match &action {
        Action::Click { .. } | Action::Hover => {
            pointer_data(&report, verb, &label).map(|data| (label.clone(), data))
        }
        Action::Press { key, .. } => Some((
            format!("{key} in {label}"),
            json!({"action": verb, "key": key, "target": label}),
        )),
        Action::SetChecked(_) => checked(&report, verb, &label),
        Action::Focus => focus(&report, &label, launched),
        Action::Fill { text } => match &report.readback {
            Some(LegacyReadback::Fill(filled)) => Some(super::fill::receipt(&label, filled, text)),
            _ => None,
        },
        Action::Type { text } => match &report.readback {
            Some(LegacyReadback::Append(typed)) => {
                Some(super::type_text::receipt(&label, typed, text))
            }
            _ => None,
        },
        Action::Select { .. } => match &report.readback {
            Some(LegacyReadback::Select(chosen)) => {
                Some(super::select::receipt(&label, chosen, verified))
            }
            _ => None,
        },
        _ => None,
    };
    let (summary, data) =
        receipt.ok_or_else(|| AppError::internal("Legacy action returned no readback"))?;
    let downloads = if no_op {
        Vec::new()
    } else {
        super::downloads::after_action(
            session,
            &opener,
            report.new_tab.as_deref(),
            deadline,
            Duration::ZERO,
        )
    };
    if let Some(tab) = report.new_tab.take() {
        match session.attach(&tab) {
            Ok(page) => {
                session.use_tab(&tab).map_err(after_delivery)?;
                let _ = session.attach(&tab);
                let _ = wait_for_load(
                    session.connection(),
                    &page,
                    deadline.capped(Duration::from_secs(3)),
                );
                report.new_tab = Some(tab);
            }
            Err(error) if is_target_gone(&error) || is_protocol_error(&error) => {}
            Err(error) => return Err(after_delivery(error)),
        }
    }
    let receipt = watched_receipt(report, downloads, |error| error)?;
    Ok(Some((
        Acted {
            verb,
            summary,
            data,
            effects: (!no_op).then_some(receipt.effects),
            known: receipt.known,
        },
        receipt.late,
    )))
}
