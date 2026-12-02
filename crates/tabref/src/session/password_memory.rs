use tabref_core::RefStore;
use tabref_page::{PasswordField, password_fields, remember_password_fields};

const STATE_FILE: &str = "password_fields.json";

fn remember(text: Option<&str>) {
    if let Some(text) = text
        && let Ok(fields) = serde_json::from_str::<Vec<PasswordField>>(text)
    {
        remember_password_fields(&fields);
    }
}

/// Loads the password fields earlier commands saw (tab, loader and backend
/// node id, never a value) so a field a show-password toggle turned into a
/// text field stays hidden in a later command.
pub(crate) fn load(store: &RefStore) -> Option<String> {
    let text = store.read_state(STATE_FILE);
    remember(text.as_deref());
    text
}

/// Saves what this process remembers, merged with what another process
/// saved since, for the next command; an empty set clears a saved one. A failed write only loses the
/// memory of a toggle, so it is not an error of the command.
pub(crate) fn save(store: &RefStore, original: Option<&str>) {
    let Ok(text) = serde_json::to_string(&password_fields()) else {
        return;
    };
    if original == Some(text.as_str()) || (original.is_none() && text == "[]") {
        return;
    }
    let before = store.read_state(STATE_FILE);
    remember(before.as_deref());
    let Ok(text) = serde_json::to_string(&password_fields()) else {
        return;
    };
    if before.as_deref() != Some(text.as_str()) && (before.is_some() || text != "[]") {
        let _ = store.write_state(STATE_FILE, &text);
    }
}

#[cfg(test)]
#[path = "password_memory_tests.rs"]
mod tests;
