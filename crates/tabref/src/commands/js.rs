use serde_json::{Value, json};
use tabref_core::contract::Engine;
use tabref_core::{AppError, Deadline};

use super::legacy_engine_call::on_current_page;
use crate::output::outcome::Outcome;
use crate::session::Session;

/// Evaluates `expression` in the current tab and prints its value: a string
/// as it is, anything else as JSON.
pub(crate) fn run(session: &mut Session, expression: &str) -> Result<Outcome, AppError> {
    let deadline = session.deadline();
    Ok(outcome(evaluate(session, expression, deadline)?))
}

fn outcome(value: Value) -> Outcome {
    let text = match &value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    Outcome::new(text, json!({ "value": value }))
}

pub(super) fn evaluate(
    session: &mut Session,
    expression: &str,
    deadline: Deadline,
) -> Result<Value, AppError> {
    on_current_page(session, |engine, tab| {
        engine.eval(tab, expression, deadline)
    })
}

#[cfg(test)]
#[path = "js_tests.rs"]
mod tests;
