use crate::state::*;

/// Canonical AX state order. Other state tokens follow in lexical order.
pub const STATE_ORDER: &[&str] = &[
    FOCUSED,
    DISABLED,
    EXPANDED,
    CHECKED,
    INDETERMINATE,
    SELECTED,
    HIDDEN,
    BUSY,
    MODAL,
    REQUIRED,
    PRESSED,
    READONLY,
    INVALID,
    MULTISELECTABLE,
    HASPOPUP,
];

pub(super) fn state_key(state: &str) -> (usize, &str) {
    let rank = STATE_ORDER
        .iter()
        .position(|known| *known == state)
        .unwrap_or(STATE_ORDER.len());
    (rank, state)
}
