use serde::{Deserialize, Serialize};

/// What an append left in the field: its whole content before and after,
/// and whether the after is the before with the typed text at its end. A
/// page may truncate (`maxlength`), reformat or reject input, so `verified`
/// can be false after a delivered edit. `secret` is set for a password
/// input, whose `previous` and `observed` are hidden, and whose typed text
/// is then not printed either.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppendOutcome {
    pub previous: String,
    pub observed: String,
    pub verified: bool,
    #[serde(default)]
    pub secret: bool,
}
