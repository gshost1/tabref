use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clap::Parser;
use tabref_core::AppError;

use super::caller_state::CallerId;
use super::request_paths::apply_paths;
use super::server_state::ServerState;
use super::wire_request::WireRequest;
use crate::cli::Cli;
use crate::cli::command::Command;
use crate::commands;
use crate::output::outcome::Outcome;

/// Runs one client command line inside the daemon, against a kept browser
/// connection, exactly as `commands::run` would in-process: the same parse,
/// the same session options, the same dispatch.
/// `cancel` is set when the client goes away, which ends the command's
/// waits and frees its tabs.
pub(crate) fn run_request(
    state: &ServerState,
    request: WireRequest,
    caller: Option<CallerId>,
    cancel: &Arc<AtomicBool>,
) -> Result<Outcome, AppError> {
    let argv = std::iter::once("tabref".to_owned()).chain(request.argv);
    let mut cli = Cli::try_parse_from(argv).map_err(|error| {
        AppError::invalid_args(format!("The daemon could not read the command: {error}"))
    })?;
    cli.cdp = request.cdp;
    apply_paths(&mut cli.command, request.paths);
    if matches!(cli.command, Command::Skill { .. }) {
        return commands::run(&cli);
    }
    let mut options = commands::session_options(&cli);
    options.stdin = request.stdin;
    let reads = commands::only_reads(&cli.command);
    if !reads {
        state.captures.clear();
    }
    let (mut session, turn) = state.checkout(&options, cancel)?;
    if reads {
        session.keep_captures(Arc::clone(&state.captures));
    }
    let outcome = match cli.command {
        Command::Connect {
            user_chrome: true, ..
        } => commands::connect::report(&mut session),
        _ => commands::dispatch_cli(&mut session, &cli, Some(request_caller(caller))),
    };
    if !reads {
        state.captures.clear();
    }
    let outcome = session.with_warning(outcome);
    state.checkin(session);
    drop(turn);
    outcome
}

fn request_caller(caller: Option<CallerId>) -> CallerId {
    caller.unwrap_or_else(|| CallerId::resolved(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_keeps_client_caller_or_uses_default_for_missing_caller() {
        assert_eq!(request_caller(None), CallerId("default".into()));
        assert_eq!(
            request_caller(Some(CallerId("client".into()))),
            CallerId("client".into())
        );
    }
}
