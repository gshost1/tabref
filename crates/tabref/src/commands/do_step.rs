use serde_json::json;
use tabref_core::contract::ActOptions;
use tabref_core::contract::legacy::LegacyLate;
use tabref_core::{AppError, Deadline};
use tabref_page::{LocateIntent, Word, scroll_into_view};

use super::act_target::{ActTarget, resolve_target};
use super::action_report::step_report;
use super::batch_step::BatchStep;
use super::do_read_steps::{expect_step, find_step, js_step, open_step, read_step, snap_step};
use super::page_url::shown_url;
use super::page_view::{record_unread, unread_note};
use super::step_done::StepDone;
use super::step_echo::{hidden_target_error, names_aim_plainly};
use super::target_spec::TargetSpec;
use super::{check, click, fill, focus, hover, press, scroll, select, type_text};
use crate::cli::{command::Command, five::see_step_command};
use crate::output::url_secrets::shown_title;
use crate::session::Session;
use crate::view::node_line::quote_text;

const VERBS: &str = "open, click, double-click, fill, type, select, check, uncheck, press, focus, hover, scroll, wait, expect, read, find, js, snap";
const DIRECTIONS: &[&str] = &["down", "up", "left", "right"];

/// Runs one step of a batch within `deadline`. The last step reports what
/// it set off in full, as the single command would.
pub(crate) fn run_step(
    session: &mut Session,
    step: &BatchStep,
    last: bool,
    deadline: Deadline,
) -> Result<StepDone, AppError> {
    let args = step.args();
    let options = act_options(&step.verb(), last);
    if let Some((acted, late)) = super::legacy_action::step(session, step, options, deadline)? {
        let before = acted
            .effects
            .as_ref()
            .map(|effects| effects.url_before.clone());
        let (mut text, mut data) = step_report(session, acted, last)?;
        if let (Some(before), Some(late)) = (before, late) {
            render_late(&mut text, &mut data, &before, late);
        }
        return Ok(StepDone { text, data });
    }
    let acted = match step.verb().as_str() {
        "open" | "goto" => return open_step(session, args, last, deadline),
        "wait" | "expect" => return expect_step(session, step, deadline),
        "read" => return read_step(session, args, deadline),
        "find" => return find_step(session, args),
        "js" => return js_step(session, step, deadline),
        "snap" => return snap_step(session),
        "see" => {
            return session
                .with_step_deadline(deadline, |session| see_step(session, args, deadline));
        }
        "scroll" => return scroll_step(session, args, deadline),
        "click" | "double-click" => {
            let count = if step.verb() == "click" { 1 } else { 2 };
            let found = target(session, args, LocateIntent::Click, deadline)?;
            click::act(session, found, count, deadline)?
        }
        "focus" => {
            let found =
                focus::field_then_control(|intent| target(session, args, intent, deadline))?;
            focus::act(session, found, deadline)?
        }
        "hover" => {
            let found = target(session, args, LocateIntent::Hover, deadline)?;
            hover::act(session, found, deadline)?
        }
        "check" | "uncheck" => {
            let wanted = step.verb() == "check";
            let found = target(session, args, LocateIntent::Check, deadline)?;
            check::act(session, found, wanted, deadline)?
        }
        "fill" => {
            let (aim, value) = split_value(step)?;
            let found = text_target(session, step, aim, deadline)?;
            fill::act(session, found, &value, deadline)?
        }
        "type" => {
            let (aim, value) = split_value(step)?;
            let found = text_target(session, step, aim, deadline)?;
            type_text::act(session, found, &value, deadline)?
        }
        "select" => {
            let (aim, value) = split_value(step)?;
            let found = target(session, aim, LocateIntent::Select, deadline)?;
            select::act(session, found, &value, deadline)?
        }
        "press" => {
            let (key, aim) = args
                .split_first()
                .ok_or_else(|| AppError::invalid_args("press needs a key, as in: press Enter"))?;
            let aim = aim.strip_prefix(&[Word::bare("in")]).unwrap_or(aim);
            let found = match aim {
                [] => None,
                words => Some(target(session, words, LocateIntent::Click, deadline)?),
            };
            press::act(session, &key.text, found, deadline)?
        }
        other => {
            return Err(AppError::invalid_args(format!(
                "'{other}' is not a step; steps are {VERBS}"
            )));
        }
    };
    let late = if let Some(effects) = &acted.effects
        && options.follow_late_navigation
    {
        let late = match session.follow_late(effects, deadline) {
            Ok(page) => page.map(|page| LegacyLate::Followed {
                url: page.url,
                title: page.title,
            }),
            Err(error) => Some(LegacyLate::Failed { error }),
        };
        late.map(|late| (effects.url_before.clone(), late))
    } else {
        None
    };
    let (mut text, mut data) = step_report(session, acted, last)?;
    if let Some((before, late)) = late {
        render_late(&mut text, &mut data, &before, late);
    }
    Ok(StepDone { text, data })
}

fn act_options(verb: &str, last: bool) -> ActOptions {
    ActOptions {
        follow_late_navigation: !last && matches!(verb, "click" | "double-click" | "press"),
        report_navigation_event: false,
    }
}

pub(super) fn render_late(
    text: &mut String,
    data: &mut serde_json::Value,
    before: &str,
    late: LegacyLate,
) {
    match late {
        LegacyLate::Followed { url, title } => {
            let summary_end = text.find('\n').unwrap_or(text.len());
            text.insert_str(
                summary_end,
                &format!(
                    " -> {} {} (after the step settled)",
                    shown_url(before, &url),
                    quote_text(&shown_title(&title, &url))
                ),
            );
        }
        LegacyLate::Failed { error } => {
            let note = unread_note("where the step led", &error);
            text.push('\n');
            text.push_str(&note);
            record_unread(data, &note);
        }
    }
}

#[cfg(test)]
#[path = "do_late_tests.rs"]
mod late_tests;

fn see_step(
    session: &mut Session,
    args: &[Word],
    deadline: Deadline,
) -> Result<StepDone, AppError> {
    if args
        .iter()
        .map(|word| word.text.as_str())
        .take_while(|word| *word != "--")
        .any(|word| word == "--png" || word.starts_with("--png="))
    {
        return Err(AppError::invalid_args(
            "--png is not available in do batches",
        ));
    }
    let (command, target_words) = see_step_command(args).map_err(|error| {
        let rendered = error.to_string();
        let line = rendered.lines().next().unwrap_or(&rendered);
        AppError::invalid_args(line.strip_prefix("error: ").unwrap_or(line))
    })?;
    match &command {
        Command::Snap {
            all: false,
            root: None,
            rows: None,
            full: false,
            from: 1,
            to: None,
        } => snap_step(session),
        Command::Find { text, role: None } => {
            let words: Vec<_> = text.iter().map(|word| Word::bare(word)).collect();
            find_step(session, &words)
        }
        Command::Read {
            section: None,
            rows: None,
            from: 1,
            to: None,
            ..
        } => read_step(session, &target_words, deadline),
        Command::Read { .. } if target_words.len() > 1 => Err(AppError::invalid_args(
            "see --text with a line or row window takes one ref",
        )),
        _ => {
            let mut report = super::dispatch(session, &command)?;
            let name = command.name();
            if name != "snap" {
                report.data["action"] = json!(name);
            }
            Ok(StepDone {
                text: format!("ok {name}\n{}", report.text),
                data: report.data,
            })
        }
    }
}

fn target(
    session: &mut Session,
    words: &[Word],
    intent: LocateIntent,
    deadline: Deadline,
) -> Result<ActTarget, AppError> {
    if words.is_empty() {
        return Err(AppError::invalid_args(
            "the step names no target; give a ref or a name",
        ));
    }
    resolve_target(session, &TargetSpec::from_words(words)?, intent, deadline)
}

/// The target of a `fill` or `type` step. When the step names it in a form
/// its echo shows (see [`names_aim_plainly`]), a failure names it too;
/// otherwise the failure repeats no word of the step, which may be the
/// text.
fn text_target(
    session: &mut Session,
    step: &BatchStep,
    aim: &[Word],
    deadline: Deadline,
) -> Result<ActTarget, AppError> {
    target(session, aim, LocateIntent::Fill, deadline).map_err(|error| {
        if names_aim_plainly(aim) {
            error
        } else {
            hidden_target_error(&step.verb(), error)
        }
    })
}

/// Splits a fill or select step into its target and its value. When the
/// target ends in a quoted name or is a ref (`fill "Title" 401 bad gateway`,
/// `fill e4 Ada Lovelace`), every word after it is the value, so the value
/// needs no quotes. Otherwise the last word is the value, and a target of
/// several bare words is refused with the advice to quote it. A value that
/// would start with a bare `in`, `after`, `before` or `nth` is refused too:
/// that is a scope the step left without a value.
pub(crate) fn split_value(step: &BatchStep) -> Result<(&[Word], String), AppError> {
    let args = step.args();
    let split = (1..args.len())
        .rev()
        .find(|&end| ends_target(&args[..end]) && TargetSpec::from_words(&args[..end]).is_ok())
        .unwrap_or(args.len().saturating_sub(1));
    let (aim, value) = args.split_at(split);
    if aim.is_empty() || value.is_empty() {
        return Err(AppError::invalid_args(format!(
            "{} needs a target and a value, as in: {} \"Price\" 62.00",
            step.verb(),
            step.verb()
        )));
    }
    if let Some(first) = value.first().filter(|word| !word.quoted)
        && SCOPES.contains(&first.text.to_ascii_lowercase().as_str())
    {
        return Err(AppError::invalid_args(format!(
            "{} has no value after its target; quote the value if it starts with in, after, before or nth",
            step.verb()
        )));
    }
    let words: Vec<&str> = value.iter().map(|word| word.text.as_str()).collect();
    Ok((aim, words.join(" ")))
}

const SCOPES: &[&str] = &["in", "after", "before", "nth"];

fn ends_target(aim: &[Word]) -> bool {
    let Some(last) = aim.last() else {
        return false;
    };
    let after_nth = aim.len() >= 2
        && aim[aim.len() - 2].text.eq_ignore_ascii_case("nth")
        && last.text.chars().all(|c| c.is_ascii_digit());
    last.quoted || after_nth || (aim.len() == 1 && is_ref(&last.text))
}

pub(crate) fn is_ref(text: &str) -> bool {
    let short = text.strip_prefix('@').unwrap_or(text);
    text.starts_with("@s")
        || short
            .strip_prefix('e')
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn scroll_step(
    session: &mut Session,
    args: &[Word],
    deadline: Deadline,
) -> Result<StepDone, AppError> {
    if args
        .iter()
        .any(|word| !word.quoted && matches!(word.text.as_str(), "--until" | "--to-end"))
    {
        return scroll::run_batch_loop(session, args, deadline);
    }
    let direction = match args.first() {
        None => Some("down"),
        Some(word) if !word.quoted => DIRECTIONS
            .iter()
            .copied()
            .find(|direction| word.text.eq_ignore_ascii_case(direction)),
        Some(_) => None,
    };
    if let Some(direction) = direction {
        let container = match args.get(1..) {
            Some(rest) if !rest.is_empty() => {
                let rest = rest.strip_prefix(&[Word::bare("in")]).unwrap_or(rest);
                Some(TargetSpec::from_words(rest)?)
            }
            _ => None,
        };
        let outcome = scroll::scroll(session, direction, container.as_ref(), None, deadline)?;
        let first = outcome.text.lines().next().unwrap_or_default();
        return Ok(StepDone {
            text: format!("ok {first}"),
            data: outcome.data,
        });
    }
    let label = if let [word] = args
        && !word.quoted
        && super::target_spec::looks_like_ref(&word.text)
        && let Some(label) =
            scroll::into_ref(session, &TargetSpec::Ref(word.text.clone()), deadline)?
    {
        label
    } else {
        let found = target(session, args, LocateIntent::Click, deadline)?;
        scroll_into_view(session.connection(), &found.session, &found.token, deadline)?;
        found.label
    };
    Ok(StepDone {
        text: format!("ok scroll {label} into view"),
        data: json!({ "action": "scroll", "target": label }),
    })
}

#[cfg(test)]
#[path = "do_step_tests.rs"]
mod tests;
