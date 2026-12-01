//! The one rule for the field values tabref never prints: what a password
//! field holds. Every view, receipt, reading, wait and search of a page
//! takes its value through here, so no output path can decide it alone.

use serde_json::Value;

use crate::outline::dom_node::DomNode;

/// What tabref prints in place of a hidden value. Its length is fixed, so
/// it does not tell the length of the value either.
pub const HIDDEN_VALUE: &str = "••••••••";

const SECRET_INPUT_TYPES: &[&str] = &["password"];

const SECRET_AUTOCOMPLETE: &[&str] = &["current-password", "new-password"];

const MASK_BULLET: char = '\u{2022}';

/// What says an element holds a secret: its `type` when it is an
/// `<input>`, its `autocomplete` attribute, and its computed
/// `-webkit-text-security`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SecretFacts<'a> {
    pub(crate) input_type: Option<&'a str>,
    pub(crate) autocomplete: Option<&'a str>,
    pub(crate) text_security: Option<&'a str>,
}

impl SecretFacts<'_> {
    /// Whether the element's value must not be printed: a password input,
    /// an input the page marks for a password manager (`autocomplete`
    /// `current-password` or `new-password`, which a show-password toggle
    /// keeps), or text the page draws masked (`-webkit-text-security` other
    /// than `none`).
    pub(crate) fn is_secret(&self) -> bool {
        let typed = self.input_type.is_some_and(|kind| {
            let kind = kind.trim();
            SECRET_INPUT_TYPES
                .iter()
                .any(|secret| kind.eq_ignore_ascii_case(secret))
        });
        let completed = self.input_type.is_some()
            && self.autocomplete.is_some_and(|tokens| {
                tokens.split_ascii_whitespace().any(|token| {
                    SECRET_AUTOCOMPLETE
                        .iter()
                        .any(|secret| token.eq_ignore_ascii_case(secret))
                })
            });
        let drawn_masked = self.text_security.is_some_and(|style| {
            let style = style.trim();
            !style.is_empty() && !style.eq_ignore_ascii_case("none")
        });
        typed || completed || drawn_masked
    }
}

/// Whether a captured DOM node holds a value tabref must not print.
pub(crate) fn is_secret_field(node: &DomNode) -> bool {
    SecretFacts {
        input_type: (node.tag() == "INPUT").then(|| node.attr("type").unwrap_or("text")),
        autocomplete: node.attr("autocomplete"),
        text_security: node.form.text_security.as_deref(),
    }
    .is_secret()
}

/// The in-page function that reports an element's [`SecretFacts`], as
/// `{ inputType, autocomplete, textSecurity }`. Page scripts embed it in
/// place of `__SECRET_FACTS__` and return what it gives as `secret`.
pub(crate) const SECRET_FACTS_JS: &str = r"(el => {
  if (!el || el.nodeType !== 1) return null;
  const view = el.ownerDocument && el.ownerDocument.defaultView;
  const style = view ? view.getComputedStyle(el) : null;
  const security = style ? (style.getPropertyValue('-webkit-text-security') || style.webkitTextSecurity || null) : null;
  return {
    inputType: el.localName === 'input' ? String(el.type) : null,
    autocomplete: el.getAttribute('autocomplete'),
    textSecurity: security,
  };
})";

/// `script` with the [`SECRET_FACTS_JS`] function in place of
/// `__SECRET_FACTS__`.
pub(crate) fn with_secret_facts(script: &str) -> String {
    script.replace("__SECRET_FACTS__", SECRET_FACTS_JS)
}

/// Whether the facts a page script reported under `secret` name a secret.
pub(crate) fn reported_secret(reply: &Value) -> bool {
    let Some(facts) = reply.get("secret") else {
        return false;
    };
    let text = |name: &str| facts.get(name).and_then(Value::as_str);
    SecretFacts {
        input_type: text("inputType"),
        autocomplete: text("autocomplete"),
        text_security: text("textSecurity"),
    }
    .is_secret()
}

/// Whether `value` is what the browser shows for a masked field: bullets
/// only, one per character, as Chrome reports a password's value.
pub(crate) fn is_browser_masked(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c == MASK_BULLET)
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
