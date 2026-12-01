//! The password fields tabref has seen, by tab, document (its loader id)
//! and backend node id. A field once seen as `type=password` stays secret
//! after a show-password toggle turns it into a text field. A toggle does
//! not load a new document, so the loader id stays; a navigation does, so
//! the node ids of a new document, which restart in a new renderer, never
//! match a field of the old one. The set lives for the process; the CLI
//! loads and saves it around each command so it outlives one command.

use std::collections::{HashSet, VecDeque};
use std::sync::{LazyLock, Mutex, PoisonError};

const MAX_REMEMBERED: usize = 512;

/// One remembered field: tab, loader id, backend node id.
pub type PasswordField = (String, String, i64);

/// The document a node belongs to: its tab, and the loader id of the
/// document when the reader knows it. A node of a document whose loader is
/// unknown is checked against every remembered document of its tab, so it
/// stays hidden (over-hiding, never under-hiding), and is not noted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DocKey<'a> {
    pub(crate) target_id: &'a str,
    pub(crate) loader_id: Option<&'a str>,
}

impl<'a> DocKey<'a> {
    pub(crate) fn new(target_id: &'a str, loader_id: Option<&'a str>) -> Self {
        Self {
            target_id,
            loader_id: loader_id.filter(|loader| !loader.is_empty()),
        }
    }
}

#[derive(Default)]
struct Seen {
    order: VecDeque<PasswordField>,
    known: HashSet<PasswordField>,
    /// Fields of documents this process saw go, so a merge with what an
    /// earlier command saved does not bring them back.
    gone: HashSet<PasswordField>,
}

impl Seen {
    fn note(&mut self, key: PasswordField) {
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

    fn forget(&mut self, keep: impl Fn(&PasswordField) -> bool) {
        self.order.retain(|field| keep(field));
        let gone: Vec<PasswordField> = self.known.iter().filter(|f| !keep(f)).cloned().collect();
        for field in gone {
            self.known.remove(&field);
            self.gone.insert(field);
        }
    }
}

static SEEN: LazyLock<Mutex<Seen>> = LazyLock::new(|| Mutex::new(Seen::default()));

fn with_seen<T>(read: impl FnOnce(&mut Seen) -> T) -> T {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    read(&mut seen)
}

/// Remembers that the node `backend_id` of document `doc` is a password
/// input. The oldest of more than 512 remembered fields is forgotten. A
/// node of a document whose loader is unknown is not remembered.
pub(crate) fn note_password_field(doc: DocKey<'_>, backend_id: i64) {
    if let Some(loader) = doc.loader_id {
        let field = (doc.target_id.to_owned(), loader.to_owned(), backend_id);
        with_seen(|seen| {
            seen.gone.remove(&field);
            seen.note(field);
        });
    }
}

/// Whether the node `backend_id` of document `doc` was seen as a password
/// input.
pub(crate) fn was_password_field(doc: DocKey<'_>, backend_id: i64) -> bool {
    with_seen(|seen| match doc.loader_id {
        Some(loader) => {
            seen.known
                .contains(&(doc.target_id.to_owned(), loader.to_owned(), backend_id))
        }
        None => seen
            .known
            .iter()
            .any(|(tab, _, backend)| tab == doc.target_id && *backend == backend_id),
    })
}

/// Forgets the fields of tab `target_id` whose document is no longer one
/// of `live_loaders`, the loaders of the documents the tab shows now.
pub(crate) fn forget_gone_documents<'a>(
    target_id: &str,
    live_loaders: impl IntoIterator<Item = &'a str>,
) {
    let live: HashSet<&str> = live_loaders.into_iter().collect();
    if live.is_empty() {
        return;
    }
    with_seen(|seen| {
        seen.forget(|(tab, loader, _)| tab != target_id || live.contains(loader.as_str()));
    });
}

/// Adds fields an earlier command saw, oldest first, except those of
/// documents this process saw go.
pub fn remember_password_fields(fields: &[PasswordField]) {
    with_seen(|seen| {
        for field in fields {
            if !field.1.is_empty() && !seen.gone.contains(field) {
                seen.note(field.clone());
            }
        }
    });
}

/// Every remembered field, oldest first, for the next command to load.
pub fn password_fields() -> Vec<PasswordField> {
    with_seen(|seen| seen.order.iter().cloned().collect())
}

#[cfg(test)]
#[path = "secret_memory_tests.rs"]
mod tests;
