use std::borrow::Cow;

use serde_json::{Value, json};
use tabref_core::AppError;
use tabref_page::{HIDDEN_VALUE, Word, is_role_word};

use super::batch_step::BatchStep;
use super::do_step::{is_ref, split_value};
use super::target_spec::TargetSpec;
use crate::output::url_secrets::redact_url;
use crate::view::node_line::quote_text;

/// The step as every result line and error of a batch echoes it, written
/// over its source before any step runs. A `fill` or `type` step never
/// shows its text: it echoes `fill "Password"` with the mask, or only
/// `fill` with the mask
/// unless its target is one ref, one quoted name, or a role and one quoted
/// name, since a bare target may hold words of the text. A `wait` or
/// `expect` step shows `value=` with the mask for the value it waits for and
/// nothing after it, since the field may be a password field. An `open`
/// or `goto` step shows its address with its secrets redacted. The step
/// still runs with its own words.
pub(crate) fn with_hidden_text(mut step: BatchStep) -> BatchStep {
    let verb_word = step.words.first().map(echo_word).unwrap_or_default();
    let shown = match step.verb().as_str() {
        "fill" | "type" => {
            let mut shown = vec![verb_word];
            if let Ok((aim, _)) = split_value(&step)
                && names_aim_plainly(aim)
            {
                shown.extend(aim.iter().map(echo_word));
            }
            shown.push(HIDDEN_VALUE.to_owned());
            shown
        }
        "wait" | "expect" => match step.words.iter().position(holds_value) {
            Some(at) => {
                let mut shown: Vec<String> = step.words[..at].iter().map(echo_word).collect();
                shown.push(hide_from_value(&step.words[at]));
                shown
            }
            None => return step,
        },
        "open" | "goto" if step.words.iter().any(holds_url_secret) => {
            step.words.iter().map(echo_redacted_word).collect()
        }
        _ => return step,
    };
    step.source = shown.join(" ");
    step
}

/// Whether a `fill` or `type` target is written in a form that cannot hold
/// words of the text: one ref, one quoted name, or a known role and one
/// quoted name, that also reads as a target.
pub(crate) fn names_aim_plainly(aim: &[Word]) -> bool {
    let plain = match aim {
        [only] => only.quoted || is_ref(&only.text),
        [role, name] => !role.quoted && is_role_word(&role.text) && name.quoted,
        _ => false,
    };
    plain && TargetSpec::from_words(aim).is_ok()
}

/// The failure to find the target of a `fill` or `type` step written in a
/// form that may hold words of the text: the same code and delivery, with
/// a message that repeats no word of the step.
pub(crate) fn hidden_target_error(verb: &str, error: AppError) -> AppError {
    let kind = error
        .details
        .as_ref()
        .and_then(|details| details.get("kind"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut hidden = AppError::new(
        error.code,
        format!(
            "the {verb} step's target was not found or could not be read; the step's words are not repeated, since they may hold the text"
        ),
    )
    .with_suggestion(format!(
        "quote the target's name, or give its ref, as in: {verb} \"Password\" two words"
    ))
    .with_disposition(error.disposition);
    if let Some(kind) = kind {
        hidden = hidden.with_details(json!({ "kind": kind }));
    }
    hidden
}

fn is_value(token: &str) -> bool {
    token
        .get(..6)
        .is_some_and(|name| name.eq_ignore_ascii_case("value="))
}

/// Whether a word holds a `value=` token, at its start or, in a quoted
/// word, after a space.
fn holds_value(word: &Word) -> bool {
    word.text.split_whitespace().any(is_value)
}

/// The word that holds the first `value=` token, as far as that token,
/// with `value=` and the mask in place of the rest.
fn hide_from_value(word: &Word) -> String {
    let mut shown: Vec<&str> = word
        .text
        .split_whitespace()
        .take_while(|token| !is_value(token))
        .collect();
    let hidden = format!("value={HIDDEN_VALUE}");
    shown.push(&hidden);
    let text = shown.join(" ");
    if word.quoted && shown.len() > 1 {
        quote_text(&text)
    } else {
        text
    }
}

fn holds_url_secret(word: &Word) -> bool {
    matches!(redact_url(&word.text), Cow::Owned(_))
}

fn echo_redacted_word(word: &Word) -> String {
    let text = redact_url(&word.text);
    if word.quoted {
        quote_text(&text)
    } else {
        text.into_owned()
    }
}

fn echo_word(word: &Word) -> String {
    if word.quoted {
        quote_text(&word.text)
    } else {
        word.text.clone()
    }
}

#[cfg(test)]
#[path = "step_echo_tests.rs"]
mod tests;
