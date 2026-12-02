//! The one rule for the field values tabref never prints: what a password
//! field holds. Every view, receipt, reading, wait and search of a page
//! takes its value through here, so no output path can decide it alone.

use serde_json::{Value, json};

use crate::ElementToken;
use crate::outline::dom_node::DomNode;
use crate::secret_memory::{DocKey, note_password_field, was_password_field};

/// What tabref prints in place of a hidden value (defined in tabref-core,
/// which the contract types that print it live in).
pub use tabref_core::contract::HIDDEN_VALUE;

const SECRET_INPUT_TYPES: &[&str] = &["password"];

/// The `autocomplete` token of an input that holds a password the user
/// already has. A reveal that swaps in a new `type=text` input keeps it;
/// `new-password` is left out, since pages put it on ordinary fields to
/// keep autofill away.
const SECRET_AUTOCOMPLETE: &str = "current-password";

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
    /// a password input, an input marked `autocomplete=current-password`,
    /// or text the page draws masked (`-webkit-text-security` other than
    /// `none`).
    pub(crate) fn is_secret(&self) -> bool {
        let current_password = self.input_type.is_some()
            && self.autocomplete.is_some_and(|tokens| {
                tokens
                    .split_ascii_whitespace()
                    .any(|token| token.eq_ignore_ascii_case(SECRET_AUTOCOMPLETE))
            });
        let drawn_masked = self.text_security.is_some_and(|style| {
            let style = style.trim();
            !style.is_empty() && !style.eq_ignore_ascii_case("none")
        });
        self.is_password() || current_password || drawn_masked
    }

    /// [`is_secret`](Self::is_secret), or an input tabref saw as a
    /// password input earlier in its tab, which a show-password toggle
    /// made a text field, in the same document. A password input seen now
    /// is remembered.
    pub(crate) fn is_secret_in(&self, doc: DocKey<'_>, backend_id: i64) -> bool {
        if self.is_password() {
            note_password_field(doc, backend_id);
            return true;
        }
        self.is_secret() || (self.input_type.is_some() && was_password_field(doc, backend_id))
    }
}

/// Whether a captured DOM node of document `doc` holds a value tabref must
/// not print.
pub(crate) fn is_secret_field(doc: DocKey<'_>, node: &DomNode) -> bool {
    SecretFacts {
        input_type: (node.tag() == "INPUT").then(|| node.attr("type").unwrap_or("text")),
        autocomplete: node.attr("autocomplete"),
        text_security: node.form.text_security.as_deref(),
    }
    .is_secret_in(doc, node.backend_id)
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

pub(crate) fn with_secret_observer(script: &str) -> String {
    with_secret_facts(script)
        .replace(
            "__SECRET_INPUT_TYPES__",
            &json!(SECRET_INPUT_TYPES).to_string(),
        )
        .replace(
            "__SECRET_AUTOCOMPLETE__",
            &json!(SECRET_AUTOCOMPLETE).to_string(),
        )
}

/// Whether the facts a page script reported under `secret` for the
/// element `token` names make it secret.
pub(crate) fn reported_secret(reply: &Value, token: &ElementToken) -> bool {
    let doc = DocKey::new(&token.target_id, Some(&token.loader_id));
    let Some(facts) = reply.get("secret") else {
        return was_password_field(doc, token.backend_node_id);
    };
    let text = |name: &str| facts.get(name).and_then(Value::as_str);
    SecretFacts {
        input_type: text("inputType"),
        autocomplete: text("autocomplete"),
        text_security: text("textSecurity"),
    }
    .is_secret_in(doc, token.backend_node_id)
}

/// `text` with every run of two or more bullets, which the browser draws
/// one per masked character, as [`HIDDEN_VALUE`], so it does not tell a
/// length. A lone bullet, the usual separator ("Home • About"), stays.
pub fn hide_bullet_runs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0usize;
    let flush = |out: &mut String, run: usize| match run {
        0 => {}
        1 => out.push(MASK_BULLET),
        _ => out.push_str(HIDDEN_VALUE),
    };
    for c in text.chars() {
        if c == MASK_BULLET {
            run += 1;
        } else {
            flush(&mut out, run);
            run = 0;
            out.push(c);
        }
    }
    flush(&mut out, run);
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
