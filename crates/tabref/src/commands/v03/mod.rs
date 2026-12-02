mod action;
mod batch;
mod engine_call;
mod open;
mod report;
mod scroll;
mod see;
mod state;
mod tabs;
mod wait;

use tabref_core::AppError;
use tabref_core::contract::{ActOptions, Action, Target, redact_url};

use crate::cli::command::Command;
use crate::commands::open_request::OpenRequest;
use crate::commands::wait_condition::Condition;
use crate::commands::wait_flags::WaitFlags;
use crate::daemon::caller_state::CallerId;
use crate::output::outcome::Outcome;
use crate::session::Session;

use self::report::failure;
use self::see::Scope;
use self::state::State;

pub(crate) fn dispatch(
    session: &mut Session,
    command: &Command,
    caller: Option<CallerId>,
    include_json: bool,
) -> Result<Outcome, AppError> {
    let state = State::open(session, caller, include_json)?;
    let mut dispatch = || {
        run(session, &state, command).map_err(|error| {
            if report::is_formatted(&error) {
                return error;
            }
            let line = command_line(command);
            see::ref_failure(session, &state, &line, &error)
                .unwrap_or_else(|| failure(&line, error, &state))
        })
    };
    if matches!(
        command,
        Command::Find { .. } | Command::Tabs | Command::Close { .. } | Command::Js { .. }
    ) {
        dispatch()
    } else {
        state.with_caller(dispatch)
    }
}

fn command_line(command: &Command) -> String {
    let verb = command.name();
    match command {
        Command::Click { target }
        | Command::DoubleClick { target }
        | Command::Fill { target, .. }
        | Command::Type { target, .. }
        | Command::Select { target, .. }
        | Command::Check { target }
        | Command::Uncheck { target }
        | Command::Focus { target }
        | Command::Hover { target }
        | Command::Upload { target, .. } => {
            format!("tabref do {verb} {target}")
        }
        Command::Press { key, target } => {
            let mut line = format!("tabref do press {key}");
            if let Some(target) = target {
                line.push(' ');
                line.push_str(target);
            }
            line
        }
        Command::Open { url, .. } => format!("tabref open {}", redact_url(url)),
        Command::Tab { tab } => format!("tabref tabs {tab}"),
        Command::Close { tab, .. } => tab.as_ref().map_or_else(
            || "tabref tabs --close".to_owned(),
            |tab| format!("tabref tabs --close {tab}"),
        ),
        Command::Snap { .. } => "tabref see".to_owned(),
        Command::Read { .. } => "tabref see --text".to_owned(),
        Command::Find { .. } => "tabref see --find".to_owned(),
        Command::Screenshot { .. } => "tabref see --png".to_owned(),
        Command::Scroll { .. } => "tabref do scroll".to_owned(),
        Command::Wait {
            text,
            gone,
            url,
            idle,
            download,
            target,
            state,
        } => {
            format!(
                "tabref do wait {}",
                wait_args(&WaitFlags {
                    text: text.as_deref(),
                    gone: gone.as_deref(),
                    url: url.as_deref(),
                    idle: *idle,
                    download: *download,
                    target: target.as_deref(),
                    state: state.as_deref(),
                })
            )
        }
        _ => format!("tabref {verb}"),
    }
}

fn run(session: &mut Session, state: &State, command: &Command) -> Result<Outcome, AppError> {
    match command {
        Command::Open {
            url,
            new_tab,
            download_dir,
            no_download_dir,
            download_max_mb,
            ..
        } => open::run(
            session,
            state,
            &format!("tabref open {}", redact_url(url)),
            url,
            &OpenRequest {
                new_tab: *new_tab,
                download_dir: download_dir.clone(),
                clear_download_dir: *no_download_dir,
                download_max_mb: *download_max_mb,
            },
        ),
        Command::Find { .. }
        | Command::Read { .. }
        | Command::Snap { .. }
        | Command::Screenshot { .. } => read_command(session, state, command),
        Command::Do {
            steps,
            step_timeout,
        } => batch::run(session, state, steps.as_deref(), *step_timeout),
        Command::Wait {
            text,
            gone,
            url,
            idle,
            download,
            target,
            state: wanted,
        } => {
            let flags = WaitFlags {
                text: text.as_deref(),
                gone: gone.as_deref(),
                url: url.as_deref(),
                idle: *idle,
                download: *download,
                target: target.as_deref(),
                state: wanted.as_deref(),
            };
            let condition = Condition::from_flags(&flags)?;
            let args = wait_args(&flags);
            wait::run(session, state, &args, condition, None)
        }
        Command::Tabs => tabs::list(session, state.include_json, "tabref tabs"),
        Command::Tab { tab } => tabs::switch(session, state, &format!("tabref tabs {tab}"), tab),
        Command::Close {
            tab,
            list,
            browser: false,
        } => tabs::close(
            session,
            state.include_json,
            &command_line(command),
            tab.as_deref(),
            *list,
        ),
        Command::Js { expression } => batch::js(session, state, expression),
        _ => direct_action(session, state, command),
    }
}

fn direct_action(
    session: &mut Session,
    state: &State,
    command: &Command,
) -> Result<Outcome, AppError> {
    let (target, action) = match command {
        Command::Click { target } => (Some(target), Action::Click { count: 1 }),
        Command::DoubleClick { target } => (Some(target), Action::Click { count: 2 }),
        Command::Fill { target, text } => (Some(target), Action::Fill { text: text.clone() }),
        Command::Type { target, text } => (Some(target), Action::Type { text: text.clone() }),
        Command::Select { target, option } => (
            Some(target),
            Action::Select {
                option: option.clone(),
            },
        ),
        Command::Check { target } => (Some(target), Action::SetChecked(true)),
        Command::Uncheck { target } => (Some(target), Action::SetChecked(false)),
        Command::Press { key, target } => (
            target.as_ref(),
            Action::Press {
                key: key.clone(),
                in_target: target.is_some(),
            },
        ),
        Command::Focus { target } => (Some(target), Action::Focus),
        Command::Hover { target } => (Some(target), Action::Hover),
        Command::Upload { target, files } => (
            Some(target),
            Action::Upload {
                files: files.clone(),
            },
        ),
        Command::Scroll {
            direction,
            target,
            px,
            until,
            to_end,
        } => {
            return scroll::command(
                session,
                state,
                scroll::ScrollRequest {
                    direction,
                    container: target.as_deref(),
                    px: *px,
                    until: until.as_deref(),
                    to_end: *to_end,
                },
            );
        }
        _ => {
            return Err(AppError::invalid_args(
                "This command does not have a 0.3 route",
            ));
        }
    };
    let line = command_line(command);
    let target = target
        .map(|text| action::target_arg(text).and_then(|spec| action::target(session, state, spec)))
        .transpose()?
        .unwrap_or(Target::Page);
    action::run(
        session,
        state,
        action::Call {
            command: &line,
            target,
            action: &action,
            options: ActOptions {
                follow_late_navigation: false,
                report_navigation_event: true,
            },
        },
    )
}

fn read_command(
    session: &mut Session,
    state: &State,
    command: &Command,
) -> Result<Outcome, AppError> {
    match command {
        Command::Snap {
            root,
            all,
            full,
            rows,
            ..
        } => {
            let opts = see::options(*all, *full, rows.as_deref())?;
            see::view(
                session,
                state,
                "tabref see",
                root.as_deref().map_or(Scope::Page, Scope::Root),
                &opts,
            )
        }
        Command::Read {
            target,
            section,
            rows,
            ..
        } => {
            let opts = see::options(false, true, rows.as_deref())?;
            let scope = if let Some(section) = section {
                Scope::Section(section)
            } else {
                target.as_deref().map_or(Scope::Main, Scope::Text)
            };
            see::view(session, state, "tabref see --text", scope, &opts)
        }
        Command::Find { text, role } => see::find(
            session,
            state,
            "tabref see --find",
            &text.join(" "),
            role.as_deref(),
        ),
        Command::Screenshot { target, out } => see::png(
            session,
            state,
            "tabref see --png",
            target.as_deref(),
            out.as_deref(),
        ),
        _ => Err(AppError::invalid_args("This is not a see command")),
    }
}

fn wait_args(flags: &WaitFlags<'_>) -> String {
    for (flag, value) in [
        ("--text", flags.text),
        ("--gone", flags.gone),
        ("--url", flags.url),
    ] {
        if let Some(value) = value {
            return format!("{flag} {value:?}");
        }
    }
    if let (Some(target), Some(state)) = (flags.target, flags.state) {
        format!("--ref {target:?} --state {state}")
    } else if flags.idle {
        "--idle".to_owned()
    } else {
        "--download".to_owned()
    }
}
