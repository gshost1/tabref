use tabref_core::contract::Control;
use tabref_page::cut_chars;

use super::super::tokens::{control_token, escape_brackets, quote};

pub(super) fn secure(control: &Control) -> bool {
    control
        .states
        .iter()
        .any(|state| matches!(state.as_str(), "type=password" | "protected" | "secure"))
}

pub(super) fn token(control: &Control, number: Option<u32>, url: &str) -> String {
    let mut token = control_token(control, number, url);
    if let Some(value) = &control.value
        && value.contains(['[', ']'])
        && !secure(control)
    {
        let mut prefix = control.clone();
        prefix.value = None;
        prefix.options.clear();
        prefix.states.clear();
        let start = control_token(&prefix, number, url).len() - 1 + " = ".len();
        let value = value.replace("\r\n", "⏎").replace(['\n', '\r'], "⏎");
        let end = start + quote(&cut_chars(&value, 80)).len();
        token.replace_range(start..end, &escape_brackets(&token[start..end]));
    }
    token
}
