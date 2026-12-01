use tabref_core::AppError;
use tabref_core::contract::{ActOptions, Action, ScrollTo, Target, Word};

use crate::output::outcome::Outcome;
use crate::session::Session;

use super::{State, action};

pub(super) fn step(
    session: &mut Session,
    state: &State,
    args: &[Word],
) -> Result<(Target, Action), AppError> {
    let mut positional = Vec::new();
    let mut words = args.iter();
    let mut until = None;
    let mut to_end = false;
    while let Some(word) = words.next() {
        if word.is_keyword("--until") || word.is_keyword("--to-end") {
            if until.is_some() || to_end {
                return Err(AppError::invalid_args(
                    "use --until TEXT or --to-end once, not both",
                ));
            }
            if word.is_keyword("--until") {
                let text = words
                    .next()
                    .filter(|word| word.quoted || !word.text.starts_with("--"))
                    .ok_or_else(|| {
                        AppError::invalid_args("--until needs TEXT; quote text containing spaces")
                    })?;
                until = Some(text.text.as_str());
            } else {
                to_end = true;
            }
        } else if !word.quoted && word.text.starts_with("--") {
            return Err(AppError::invalid_args(format!(
                "unknown scroll option '{}'",
                word.text
            )));
        } else {
            positional.push(word.clone());
        }
    }
    let mut args = positional.as_slice();
    let direction = args.first().map_or("down", |word| word.text.as_str());
    let Some((dx, dy)) = scroll_delta(direction, 600) else {
        if until.is_some() || to_end {
            return Err(AppError::invalid_args(
                "--until and --to-end require a scroll direction, not a REF",
            ));
        }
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
    Ok((
        target,
        direction_action(dx, dy, until.map(str::to_owned), to_end),
    ))
}

pub(super) struct ScrollRequest<'a> {
    pub(super) direction: &'a str,
    pub(super) container: Option<&'a str>,
    pub(super) px: Option<u32>,
    pub(super) until: Option<&'a [String]>,
    pub(super) to_end: bool,
}

pub(super) fn command(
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
        (
            target,
            direction_action(dx, dy, until.map(|text| text.join(" ")), to_end),
        )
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
                report_navigation_event: true,
            },
        },
    )
}

fn direction_action(dx: f64, dy: f64, until: Option<String>, to_end: bool) -> Action {
    Action::Scroll(if let Some(text) = until {
        ScrollTo::Until { text, dx, dy }
    } else if to_end {
        ScrollTo::End { dx, dy }
    } else {
        ScrollTo::By { dx, dy }
    })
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
