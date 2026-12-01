//! The one rule for the field values tabref never prints: what a password
//! field holds. Every view, receipt, reading, wait and search of a page
//! takes its value through here, so no output path can decide it alone.

use serde_json::Value;

use crate::ElementToken;
use crate::outline::dom_node::DomNode;
use crate::secret_memory::{note_password_field, was_password_field};

/// What tabref prints in place of a hidden value. Its length is fixed, so
/// it does not tell the length of the value either.
pub const HIDDEN_VALUE: &str = "••••••••";

const SECRET_INPUT_TYPES: &[&str] = &["password"];

const MASK_BULLET: char = '\u{2022}';

/// What says an element holds a secret: its `type` when it is an
/// `<input>`, and its computed `-webkit-text-security`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SecretFacts<'a> {
    pub(crate) input_type: Option<&'a str>,
    pub(crate) text_security: Option<&'a str>,
}

impl SecretFacts<'_> {
    /// Whether the element is a password input now.
    pub(crate) fn is_password(&self) -> bool {
        self.input_type.is_some_and(|kind| {
            let kind = kind.trim();
            SECRET_INPUT_TYPES
                .iter()
                .any(|secret| kind.eq_ignore_ascii_case(secret))
        })
    }

    /// Whether the element's value must not be printed by what it is now:
    /// a password input, or text the page draws masked
    /// (`-webkit-text-security` other than `none`).
    pub(crate) fn is_secret(&self) -> bool {
        let drawn_masked = self.text_security.is_some_and(|style| {
            let style = style.trim();
            !style.is_empty() && !style.eq_ignore_ascii_case("none")
        });
        self.is_password() || drawn_masked
    }

    /// [`is_secret`](Self::is_secret), or an input tabref saw as a
    /// password input earlier in its tab, which a show-password toggle
    /// made a text field. A password input seen now is remembered.
    pub(crate) fn is_secret_in(&self, target_id: &str, backend_id: i64) -> bool {
        if self.is_password() {
            note_password_field(target_id, backend_id);
            return true;
        }
        self.is_secret() || (self.input_type.is_some() && was_password_field(target_id, backend_id))
    }
}

/// Whether a captured DOM node of tab `target_id` holds a value tabref must
/// not print.
pub(crate) fn is_secret_field(target_id: &str, node: &DomNode) -> bool {
    SecretFacts {
        input_type: (node.tag() == "INPUT").then(|| node.attr("type").unwrap_or("text")),
        text_security: node.form.text_security.as_deref(),
    }
    .is_secret_in(target_id, node.backend_id)
}

/// The in-page function that reports an element's [`SecretFacts`], as
/// `{ inputType, textSecurity }`. Page scripts embed it in
/// place of `__SECRET_FACTS__` and return what it gives as `secret`.
pub(crate) const SECRET_FACTS_JS: &str = r"(el => {
  if (!el || el.nodeType !== 1) return null;
  const view = el.ownerDocument && el.ownerDocument.defaultView;
  const style = view ? view.getComputedStyle(el) : null;
  const security = style ? (style.getPropertyValue('-webkit-text-security') || style.webkitTextSecurity || null) : null;
  return {
    inputType: el.localName === 'input' ? String(el.type) : null,
    textSecurity: security,
  };
})";

/// `script` with the [`SECRET_FACTS_JS`] function in place of
/// `__SECRET_FACTS__`.
pub(crate) fn with_secret_facts(script: &str) -> String {
    script.replace("__SECRET_FACTS__", SECRET_FACTS_JS)
}

/// Whether the facts a page script reported under `secret` for the
/// element `token` names make it secret.
pub(crate) fn reported_secret(reply: &Value, token: &ElementToken) -> bool {
    let Some(facts) = reply.get("secret") else {
        return was_password_field(&token.target_id, token.backend_node_id);
    };
    let text = |name: &str| facts.get(name).and_then(Value::as_str);
    SecretFacts {
        input_type: text("inputType"),
        text_security: text("textSecurity"),
    }
    .is_secret_in(&token.target_id, token.backend_node_id)
}

/// `text` with every run of bullets, which the browser draws one per
/// masked character, as [`HIDDEN_VALUE`], so it does not tell a length.
pub fn hide_bullet_runs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if c == MASK_BULLET {
            if !in_run {
                out.push_str(HIDDEN_VALUE);
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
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
