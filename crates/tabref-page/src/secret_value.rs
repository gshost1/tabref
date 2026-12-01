//! The one rule for the field values tabref never prints: what a password
//! input holds. Every view, receipt, reading, wait and search of a page
//! takes its value through here, so no output path can decide it alone.

use crate::outline::dom_node::DomNode;

/// What tabref prints in place of a hidden value. Its length is fixed, so
/// it does not tell the length of the value either.
pub const HIDDEN_VALUE: &str = "••••••••";

const SECRET_INPUT_TYPES: &[&str] = &["password"];

/// Whether an `<input>` of this type holds a value tabref must not print.
pub(crate) fn is_secret_input_type(input_type: &str) -> bool {
    let input_type = input_type.trim();
    SECRET_INPUT_TYPES
        .iter()
        .any(|secret| input_type.eq_ignore_ascii_case(secret))
}

/// Whether a captured DOM node is an input whose value tabref must not
/// print.
pub(crate) fn is_secret_field(node: &DomNode) -> bool {
    node.tag() == "INPUT" && is_secret_input_type(node.attr("type").unwrap_or("text"))
}

/// Whether the `inputType` a page script reported (the element's `type`
/// when it is an `<input>`) names a secret input.
pub(crate) fn reported_secret(reply: &serde_json::Value) -> bool {
    reply
        .get("inputType")
        .and_then(serde_json::Value::as_str)
        .is_some_and(is_secret_input_type)
}

/// `value` as tabref may print it: [`HIDDEN_VALUE`] when it is secret and
/// not empty, so an empty field still reads as empty.
pub fn shown_value(secret: bool, value: &str) -> String {
    if secret && !value.is_empty() {
        HIDDEN_VALUE.to_owned()
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
#[path = "secret_value_tests.rs"]
mod tests;
