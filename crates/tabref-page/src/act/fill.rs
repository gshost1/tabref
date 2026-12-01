use std::sync::LazyLock;

use serde_json::{Value, json};
use tabref_core::{AppError, Deadline};

use super::element_call::ElementCall;
use super::element_errors::not_editable;
use super::fill_outcome::FillOutcome;
use super::input_value::{assign_value, part_of_input};
use super::input_value_kind::InputValueKind;
use super::key_press::press_key;
use super::remote_element::{call_function, with_element};
use super::value_target::ValueTarget;
use crate::secret_value::{reported_secret, shown_value, with_secret_facts};
use crate::{CdpConnection, ElementToken, PageSession};

const PREPARE_FILL: &str = r"function() {
  const facts = __SECRET_FACTS__;
  const TEXT_TYPES = ['text', 'search', 'url', 'tel', 'email', 'password'];
  const VALUE_TYPES = ['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range', 'number'];
  const tag = this.localName;
  if (tag === 'input' && VALUE_TYPES.includes(this.type)) {
    if (this.disabled || this.readOnly) return { editable: false, reason: this.disabled ? 'disabled' : 'read-only' };
    return { valueType: this.type };
  }
  const root = this.getRootNode ? this.getRootNode() : null;
  const host = root && root !== this ? root.host : null;
  if (host && host.localName === 'input' && VALUE_TYPES.includes(host.type)) return { editable: false, partOf: host.type };
  const control = tag === 'textarea' || (tag === 'input' && TEXT_TYPES.includes(this.type));
  if (tag === 'input' && !control) return { editable: false, reason: 'input type ' + this.type };
  if (control && (this.disabled || this.readOnly)) return { editable: false, reason: this.disabled ? 'disabled' : 'read-only' };
  if (!control && !this.isContentEditable) return { editable: false, reason: 'not editable' };
  this.focus();
  if (control) {
    try { this.select(); } catch (error) { return { editable: false, reason: 'no text selection' }; }
    return { editable: true, before: String(this.value), secret: facts(this) };
  }
  const shown = this.innerText !== undefined ? this.innerText : this.textContent;
  const doc = this.ownerDocument;
  const range = doc.createRange();
  range.selectNodeContents(this);
  const selection = doc.getSelection();
  selection.removeAllRanges();
  selection.addRange(range);
  return { editable: true, before: shown === null ? null : String(shown), secret: facts(this) };
}";

const READ_FILLED: &str = r"function() {
  const facts = __SECRET_FACTS__;
  if (this.localName === 'input' || this.localName === 'textarea') return { text: String(this.value), secret: facts(this) };
  const text = this.innerText !== undefined ? this.innerText : this.textContent;
  return { text: text === null || text === undefined ? null : String(text), secret: facts(this) };
}";

static PREPARE: LazyLock<String> = LazyLock::new(|| with_secret_facts(PREPARE_FILL));

static READ_BACK: LazyLock<String> = LazyLock::new(|| with_secret_facts(READ_FILLED));

/// Replaces the node's text: focuses it, selects its whole content, inserts
/// `text` as one input edit, as a paste would, and reads the text back.
/// Empty `text` deletes the selection. A node that cannot take text (a
/// button, a checkbox, a disabled or read-only field) is
/// `ACTION_NOT_SUPPORTED` before anything is typed. An input that takes its
/// value whole (date, time, datetime-local, month, week, color, range) is
/// assigned `text` in its own format instead (a number input too), and one
/// part of such an input,
/// such as its hours field, is `ACTION_NOT_SUPPORTED` naming the input.
/// The value of a secret field comes back hidden, before and after, when
/// the field was secret before the edit or is after it.
pub fn fill(
    connection: &mut CdpConnection,
    session: &PageSession,
    token: &ElementToken,
    text: &str,
    deadline: Deadline,
) -> Result<FillOutcome, AppError> {
    with_element(
        connection,
        session,
        token,
        deadline,
        |connection, object| {
            let prepared = call_function(connection, session, object, script(&PREPARE), deadline)?;
            if let Some(kind) = prepared
                .get("valueType")
                .and_then(Value::as_str)
                .and_then(InputValueKind::from_input_type)
            {
                let target = ValueTarget {
                    kind,
                    text,
                    backend_node_id: token.backend_node_id,
                };
                return assign_value(connection, session, object, target, deadline);
            }
            if let Some(input_type) = prepared.get("partOf").and_then(Value::as_str) {
                return Err(part_of_input(token.backend_node_id, input_type));
            }
            if prepared.get("editable").and_then(Value::as_bool) != Some(true) {
                let reason = prepared.get("reason").and_then(Value::as_str);
                return Err(not_editable(token.backend_node_id, reason));
            }
            if text.is_empty() {
                press_key(connection, session, "Backspace", deadline)?;
            } else {
                connection.call(
                    "Input.insertText",
                    json!({ "text": text }),
                    Some(&session.session_id),
                    deadline,
                )?;
            }
            let read_back =
                call_function(connection, session, object, script(&READ_BACK), deadline)?;
            let observed = read_back
                .get("text")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let secret = reported_secret(&prepared, token) || reported_secret(&read_back, token);
            let shown = |value: &str| shown_value(secret, value);
            let previous = prepared.get("before").and_then(Value::as_str).map(shown);
            Ok(FillOutcome {
                verified: observed
                    .as_deref()
                    .is_some_and(|observed| observed.trim_end_matches('\n') == text),
                observed: observed.as_deref().map(shown),
                assigned: None,
                previous,
                secret,
            })
        },
    )
}

fn script(function: &'static LazyLock<String>) -> ElementCall {
    ElementCall {
        function: function.as_str(),
        arguments: Vec::new(),
    }
}

#[cfg(test)]
#[path = "fill_tests.rs"]
mod tests;
