//! The password fields tabref has seen, by tab and backend node id. A field
//! once seen as `type=password` stays secret after a show-password toggle
//! turns it into a text field. The set lives for the process; the CLI loads
//! and saves it around each command so it outlives one command.

use std::collections::{HashSet, VecDeque};
use std::sync::{LazyLock, Mutex, PoisonError};

const MAX_REMEMBERED: usize = 512;

#[derive(Default)]
struct Seen {
    order: VecDeque<(String, i64)>,
    known: HashSet<(String, i64)>,
}

impl Seen {
    fn note(&mut self, key: (String, i64)) {
        if !self.known.insert(key.clone()) {
            return;
        }
        self.order.push_back(key);
        while self.order.len() > MAX_REMEMBERED {
            if let Some(oldest) = self.order.pop_front() {
                self.known.remove(&oldest);
            }
        }
    }
}

static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(|| Mutex::new(Seen::default()));

fn with_seen<T>(read: impl FnOnce(&mut Seen) -> T) -> T {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    read(&mut seen)
}

/// Remembers that the node `backend_id` of tab `target_id` is a password
/// input. The oldest of more than 512 remembered fields is forgotten.
pub(crate) fn note_password_field(target_id: &str, backend_id: i64) {
    with_seen(|seen| seen.note((target_id.to_owned(), backend_id)));
}

/// Whether the node `backend_id` of tab `target_id` was seen as a
/// password input.
pub(crate) fn was_password_field(target_id: &str, backend_id: i64) -> bool {
    with_seen(|seen| seen.known.contains(&(target_id.to_owned(), backend_id)))
}

/// Adds fields an earlier command saw, oldest first.
pub fn remember_password_fields(fields: &[(String, i64)]) {
    for (target_id, backend_id) in fields {
        note_password_field(target_id, *backend_id);
    }
}

/// Every remembered field, oldest first, for the next command to load.
pub fn password_fields() -> Vec<(String, i64)> {
    with_seen(|seen| seen.order.iter().cloned().collect())
}

#[cfg(test)]
#[path = "secret_memory_tests.rs"]
mod tests;
