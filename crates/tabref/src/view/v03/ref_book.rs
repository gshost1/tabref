use std::collections::HashMap;
use std::fmt::{self, Write as _};
use std::fs::File;

use tabref_core::contract::NodeId;
use tabref_core::{AppError, RefStore};

use super::counter::{lock_numbering, next_number, write_next_number};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefError {
    Malformed,
    StaleRef,
    RefOtherTab,
}

impl fmt::Display for RefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "ref_malformed",
            Self::StaleRef => "stale_ref",
            Self::RefOtherTab => "ref_other_tab",
        })
    }
}

pub(crate) struct RefBook {
    store: Option<RefStore>,
    tab: String,
    next: u32,
    by_tab: HashMap<String, HashMap<NodeId, u32>>,
    owners: HashMap<u32, (String, NodeId)>,
    error: Option<AppError>,
}

impl RefBook {
    pub(crate) fn open(store: RefStore, tab: &str) -> Self {
        let mut book = Self::memory(tab, 1, HashMap::new());
        book.store = Some(store);
        book
    }

    pub(crate) fn memory(
        tab: &str,
        next: u32,
        by_tab: HashMap<String, HashMap<NodeId, u32>>,
    ) -> Self {
        let owners = by_tab
            .iter()
            .flat_map(|(tab, refs)| {
                refs.iter()
                    .map(|(&id, &number)| (number, (tab.clone(), id)))
            })
            .collect();
        Self {
            store: None,
            tab: tab.to_owned(),
            next,
            by_tab,
            owners,
            error: None,
        }
    }

    pub(crate) fn select_tab(&mut self, tab: &str) {
        if self.tab != tab {
            tab.clone_into(&mut self.tab);
        }
    }

    pub(crate) fn resolve(&self, tab: &str, reference: &str) -> Result<NodeId, RefError> {
        let number: u32 = reference
            .strip_prefix('e')
            .filter(|digits| {
                !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
            .and_then(|digits| digits.parse().ok())
            .ok_or(RefError::Malformed)?;
        let stored;
        let (owner, id) = if let Some((owner, id)) = self.owners.get(&number) {
            (owner.as_str(), *id)
        } else {
            stored = self
                .store
                .as_ref()
                .and_then(|store| store.read_state(&owner_key(number)))
                .ok_or(RefError::StaleRef)?;
            let (id, owner) = stored.split_once('\n').ok_or(RefError::StaleRef)?;
            (owner, NodeId(id.parse().map_err(|_| RefError::StaleRef)?))
        };
        if owner == tab {
            Ok(id)
        } else {
            Err(RefError::RefOtherTab)
        }
    }

    pub(crate) fn number(&self, tab: &str, id: NodeId) -> Option<u32> {
        self.by_tab
            .get(tab)
            .and_then(|refs| refs.get(&id).copied())
            .or_else(|| {
                self.store
                    .as_ref()?
                    .read_state(&node_key(tab, id))?
                    .parse()
                    .ok()
            })
    }

    pub(crate) fn tab(&self) -> &str {
        &self.tab
    }

    pub(super) fn numbering(&mut self) -> Numbering<'_> {
        let lock = self
            .store
            .as_ref()
            .and_then(|store| match lock_numbering(store) {
                Ok(lock) => {
                    self.next = self.next.max(next_number(store));
                    Some(lock)
                }
                Err(error) => {
                    self.error = Some(error);
                    None
                }
            });
        let next = self.next;
        Numbering {
            book: self,
            lock,
            start: next,
            next,
            pending: HashMap::new(),
            ordered: Vec::new(),
        }
    }

    pub(crate) fn take_error(&mut self) -> Option<AppError> {
        self.error.take()
    }
}

pub(super) struct Numbering<'a> {
    book: &'a mut RefBook,
    lock: Option<File>,
    start: u32,
    next: u32,
    pending: HashMap<NodeId, u32>,
    ordered: Vec<NodeId>,
}

impl Numbering<'_> {
    pub(super) fn number(&mut self, id: NodeId) -> Option<u32> {
        if let Some(number) = self.pending.get(&id) {
            return Some(*number);
        }
        if let Some(number) = self.book.number(&self.book.tab, id) {
            return Some(number);
        }
        if self.book.store.is_some() && self.lock.is_none() {
            return None;
        }
        let number = self.next;
        self.next = number.checked_add(1)?;
        self.pending.insert(id, number);
        self.ordered.push(id);
        Some(number)
    }

    pub(super) fn mark(&self) -> u32 {
        self.next
    }

    pub(super) fn rewind(&mut self, next: u32) {
        while self.next > next {
            self.next -= 1;
            if let Some(id) = self.ordered.pop() {
                self.pending.remove(&id);
            }
        }
    }

    pub(super) fn finish(self) {
        if self.ordered.is_empty() {
            return;
        }
        self.book.next = self.next;
        if let Err(error) = self.save() {
            self.book.error = Some(error);
            return;
        }
        for id in self.ordered {
            let number = self.pending[&id];
            self.book
                .by_tab
                .entry(self.book.tab.clone())
                .or_default()
                .insert(id, number);
            self.book.owners.insert(number, (self.book.tab.clone(), id));
        }
    }

    fn save(&self) -> Result<(), AppError> {
        let Some(store) = &self.book.store else {
            return Ok(());
        };
        write_next_number(store, self.next)?;
        for (id, number) in self.ordered.iter().zip(self.start..) {
            store.write_state(&owner_key(number), &format!("{}\n{}", id.0, self.book.tab))?;
            store.write_state(&node_key(&self.book.tab, *id), &number.to_string())?;
        }
        Ok(())
    }
}

fn owner_key(number: u32) -> String {
    format!("refs-v03-owner-{number}")
}

fn node_key(tab: &str, id: NodeId) -> String {
    let mut key = String::from("refs-v03-tab-");
    for byte in tab.bytes() {
        let _ = write!(key, "{byte:02x}");
    }
    let _ = write!(key, "-{}", id.0);
    key
}

#[cfg(test)]
mod tests {
    use std::fs::{OpenOptions, TryLockError};
    use std::sync::Barrier;

    use super::super::counter::allocate;
    use super::*;

    #[test]
    fn ref_book_and_legacy_allocator_share_the_counter_lock() -> Result<(), AppError> {
        let dir = std::env::temp_dir().join(tabref_core::new_snapshot_id());
        let store = RefStore::new(&dir);
        let mut book = RefBook::open(store.clone(), "a");
        let mut numbers = book.numbering();
        assert_eq!(numbers.number(NodeId(42)), Some(1));
        let probe = OpenOptions::new()
            .write(true)
            .open(dir.join("refs-next.lock"))?;
        assert!(matches!(probe.try_lock(), Err(TryLockError::WouldBlock)));
        drop(probe);

        let ready = Barrier::new(2);
        let legacy = std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                ready.wait();
                allocate(&RefStore::new(&dir), |next| {
                    let number = *next;
                    *next += 1;
                    number
                })
            });
            ready.wait();
            numbers.finish();
            match writer.join() {
                Ok(result) => result,
                Err(panic) => std::panic::resume_unwind(panic),
            }
        })?;
        assert_eq!(legacy, 2);
        assert_eq!(book.number("a", NodeId(42)), Some(1));
        assert_eq!(next_number(&store), 3);
        if let Some(error) = book.take_error() {
            return Err(error);
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
