use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clap::Parser;
use serde_json::Value;
use tabref_core::AppError;

use super::caller_state::CallerId;
use super::request_paths::apply_paths;
use super::server_state::ServerState;
use super::wire_request::WireRequest;
use crate::cli::command::Command;
use crate::cli::{Cli, OutputFormat};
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
    if matches!(cli.format, OutputFormat::V03) && !cli.json {
        text_only(outcome)
    } else {
        outcome
    }
}

fn text_only(mut outcome: Result<Outcome, AppError>) -> Result<Outcome, AppError> {
    match &mut outcome {
        Ok(outcome) => outcome.data = Value::Null,
        Err(error) => {
            if let Some(envelope) = error
                .details
                .as_mut()
                .and_then(|details| details.get_mut("format_03"))
                .filter(|envelope| envelope.is_string())
            {
                *envelope = Value::String(String::new());
            }
        }
    }
    outcome
}

fn request_caller(caller: Option<CallerId>) -> CallerId {
    caller.unwrap_or_else(|| CallerId::resolved(None))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn daemon_keeps_client_caller_or_uses_default_for_missing_caller() {
        assert_eq!(request_caller(None), CallerId("default".into()));
        assert_eq!(
            request_caller(Some(CallerId("client".into()))),
            CallerId("client".into())
        );
    }

    #[test]
    fn text_only_wire_reply_omits_data_and_preserves_text_and_error_output() {
        use crate::daemon::wire_reply::WireReply;
        use crate::output::emit::error_text;
        use serde_json::json;
        use tabref_core::ErrorCode;

        let outcome = Ok(Outcome::new(
            "page view",
            json!({ "format_03": "large envelope" }),
        ));
        let reply = WireReply::from_result(&text_only(outcome));
        let serialized = serde_json::to_value(&reply).unwrap();
        assert_eq!(serialized["text"], "page view");
        assert!(serialized.get("data").is_none());
        assert_eq!(
            reply.into_result().unwrap(),
            Outcome::new("page view", Value::Null)
        );

        let error = AppError::new(ErrorCode::StaleRef, "gone").with_details(json!({
            "format_03": "large error envelope",
            "text": "error stale_ref: gone\npage changed: full view",
            "warnings": ["unverified connection"],
        }));
        let expected = error_text(&error);
        let reply = WireReply::from_result(&text_only(Err(error)));
        let error = reply.into_result().unwrap_err();
        assert_eq!(error.code, ErrorCode::StaleRef);
        assert_eq!(error_text(&error), expected);
        assert_eq!(error.details.unwrap()["format_03"], "");
    }
}
