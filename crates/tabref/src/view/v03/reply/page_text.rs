use tabref_core::contract::Control;

use super::super::tokens::control_token;

pub(super) fn secure(control: &Control) -> bool {
    control
        .states
        .iter()
        .any(|state| matches!(state.as_str(), "type=password" | "protected" | "secure"))
}

pub(super) fn token(control: &Control, number: Option<u32>, url: &str) -> String {
    control_token(control, number, url, false).text
}
