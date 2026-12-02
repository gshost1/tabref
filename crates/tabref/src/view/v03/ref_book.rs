use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;

use tabref_core::contract::{Block, Control, Item, NodeId, PageModel};
use tabref_core::{AppError, RefStore};

use super::counter::book::{Entry, RefIndex, TabRefs, parse_number, tab_key};
use super::counter::{
    lock_numbering, lock_state, next_number, stored_next_number, write_next_number,
};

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

struct Storage {
    store: RefStore,
    tabs: RefCell<HashMap<String, TabRefs>>,
    index: RefCell<Option<RefIndex>>,
    active: RefCell<Option<(String, File)>>,
    error: RefCell<Option<AppError>>,
}

impl Storage {
    /// Hold the tab lock across numbering and printing. The session lock
    /// is nested inside it only when accessing the shared counter or index.
    fn begin(&self, tab: &str) -> Result<(), AppError> {
        if self
            .active
            .borrow()
            .as_ref()
            .is_some_and(|(active, _)| active != tab)
        {
            self.flush();
        }
        if self.active.borrow().is_none() {
            let key = tab_key(tab);
            let lock = lock_state(&self.store, &format!("{key}.lock"))?;
            let refs = TabRefs::load(&self.store, &key);
            self.tabs.borrow_mut().insert(tab.to_owned(), refs);
            self.active.replace(Some((tab.to_owned(), lock)));
        }
        Ok(())
    }

    fn flush(&self) {
        if let Some((tab, _lock)) = self.active.take()
            && let Some(refs) = self.tabs.borrow_mut().get_mut(&tab)
        {
            let changed_membership = refs.added;
            if let Err(error) = refs.save(&self.store, &tab) {
                self.error.replace(Some(error));
            }
            if changed_membership {
                self.index.take();
            }
        }
    }

    fn tab<T>(&self, tab: &str, read: impl FnOnce(&TabRefs) -> T) -> T {
        let mut tabs = self.tabs.borrow_mut();
        if let Some(refs) = tabs.get(tab) {
            return read(refs);
        }
        let refs = TabRefs::load(&self.store, &tab_key(tab));
        let result = read(&refs);
        tabs.insert(tab.to_owned(), refs);
        result
    }

    fn owner_tab(&self, number: u32) -> Option<String> {
        self.index
            .borrow_mut()
            .get_or_insert_with(|| RefIndex::load(&self.store, false).0)
            .owner(number)
    }
}

pub(crate) struct RefBook {
    storage: Option<Storage>,
    preview_store: Option<RefStore>,
    tab: String,
    next: u32,
    memory: HashMap<String, HashMap<NodeId, u32>>,
}

impl RefBook {
    pub(crate) fn open(store: RefStore, tab: &str) -> Self {
        let mut book = Self::memory(tab, 1, HashMap::new());
        book.storage = Some(Storage {
            store,
            tabs: RefCell::default(),
            index: RefCell::default(),
            active: RefCell::default(),
            error: RefCell::default(),
        });
        book
    }

    pub(crate) fn memory(
        tab: &str,
        next: u32,
        memory: HashMap<String, HashMap<NodeId, u32>>,
    ) -> Self {
        Self {
            storage: None,
            preview_store: None,
            tab: tab.to_owned(),
            next,
            memory,
        }
    }

    pub(super) fn preview(&self, tab: &str, known: HashMap<NodeId, u32>) -> Self {
        let mut book = Self::memory(tab, self.next, [(tab.to_owned(), known)].into());
        book.preview_store = self.storage.as_ref().map(|storage| storage.store.clone());
        book
    }

    pub(crate) fn select_tab(&mut self, tab: &str) {
        if self.tab != tab {
            self.flush();
            tab.clone_into(&mut self.tab);
        }
    }

    pub(crate) fn resolve(&self, tab: &str, reference: &str) -> Result<NodeId, RefError> {
        let (owner, id) = self.owner(reference)?;
        if owner == tab {
            Ok(id)
        } else {
            Err(RefError::RefOtherTab)
        }
    }

    pub(crate) fn owner(&self, reference: &str) -> Result<(String, NodeId), RefError> {
        let number = parse_number(reference).ok_or(RefError::Malformed)?;
        if let Some(storage) = &self.storage {
            let (tab, entry) = self.entry(storage, number).ok_or(RefError::StaleRef)?;
            Ok((tab, entry.0))
        } else {
            self.memory
                .iter()
                .find_map(|(tab, refs)| {
                    refs.iter()
                        .find(|(_, n)| **n == number)
                        .map(|(&id, _)| (tab.clone(), id))
                })
                .ok_or(RefError::StaleRef)
        }
    }

    fn entry(&self, storage: &Storage, number: u32) -> Option<(String, Entry)> {
        if let Some(entry) = storage.tab(&self.tab, |refs| refs.entries.get(&number).cloned()) {
            return Some((self.tab.clone(), entry));
        }
        let tab = storage.owner_tab(number)?;
        storage
            .tab(&tab, |refs| refs.entries.get(&number).cloned())
            .map(|entry| (tab, entry))
    }

    pub(crate) fn retired_token(&self, reference: &str) -> Option<String> {
        let (_, (_, token)) = self.entry(self.storage.as_ref()?, parse_number(reference)?)?;
        token
    }

    pub(crate) fn remember_printed(&self, model: &PageModel, ids: &[NodeId]) {
        fn visit<'a>(
            block: &'a Block,
            ids: &HashSet<NodeId>,
            found: &mut HashMap<NodeId, &'a Control>,
        ) {
            for item in &block.items {
                match item {
                    Item::Block(child) => visit(child, ids, found),
                    Item::Control(control) if ids.contains(&control.id) => {
                        found.insert(control.id, control);
                    }
                    _ => {}
                }
            }
        }
        if self.storage.is_some() && !ids.is_empty() {
            let wanted = ids.iter().copied().collect();
            let mut found = HashMap::new();
            for block in [&model.dialogs, &model.body] {
                visit(block, &wanted, &mut found);
            }
            for id in ids {
                if let Some(control) = found.get(id) {
                    self.remember_control(control, &model.tab);
                }
            }
        }
        self.flush();
    }

    pub(crate) fn remember_control(&self, control: &Control, tab: &str) {
        let Some(storage) = &self.storage else {
            return;
        };
        if storage.error.borrow().is_some() {
            return;
        }
        if storage
            .active
            .borrow()
            .as_ref()
            .is_none_or(|(active, _)| active != tab)
        {
            if let Err(error) = storage.begin(tab) {
                storage.error.replace(Some(error));
                return;
            }
        }
        if let Some(refs) = storage.tabs.borrow_mut().get_mut(tab) {
            refs.remember(control.id, |number| {
                super::tokens::retired_token(control, Some(number))
            });
        }
    }

    pub(crate) fn number(&self, tab: &str, id: NodeId) -> Option<u32> {
        if let Some(storage) = &self.storage {
            storage.tab(tab, |refs| refs.by_node.get(&id).copied())
        } else {
            self.memory.get(tab)?.get(&id).copied()
        }
    }

    pub(crate) fn tab(&self) -> &str {
        &self.tab
    }

    pub(super) fn numbering(&mut self) -> Numbering<'_> {
        if let Some(storage) = &self.storage
            && let Err(error) = storage.begin(&self.tab)
        {
            storage.error.replace(Some(error));
        }
        let next = self.next;
        Numbering {
            book: self,
            lock: None,
            reserved: false,
            next,
            pending: HashMap::new(),
            ordered: Vec::new(),
        }
    }

    fn flush(&self) {
        if let Some(storage) = &self.storage {
            storage.flush();
        }
    }

    pub(crate) fn take_error(&mut self) -> Option<AppError> {
        self.flush();
        self.storage.as_ref()?.error.take()
    }
}

impl Drop for RefBook {
    fn drop(&mut self) {
        self.flush();
    }
}

pub(super) struct Numbering<'a> {
    book: &'a mut RefBook,
    lock: Option<File>,
    reserved: bool,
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
        if !self.reserved {
            if let Some(storage) = &self.book.storage {
                self.lock = lock_numbering(&storage.store).ok();
                let stored = stored_next_number(&storage.store);
                let book_next = storage.tab(&self.book.tab, |refs| refs.next);
                let mut counter_next = stored.unwrap_or(1);
                if stored.is_none() || counter_next == 1 || counter_next < book_next {
                    match super::counter::book::recover_next_number(&storage.store, book_next) {
                        Ok(recovered) => counter_next = recovered,
                        Err(error) => {
                            storage.error.replace(Some(error));
                            return None;
                        }
                    }
                }
                self.next = self.next.max(counter_next);
            } else if let Some(store) = self.book.preview_store.take() {
                self.next = self.next.max(next_number(&store));
                self.book.next = self.next;
            }
            self.reserved = true;
        }
        let number = self.next;
        self.next = number.checked_add(1)?;
        self.pending.insert(id, number);
        self.ordered.push(id);
        Some(number)
    }

    pub(super) fn mark(&self) -> u32 {
        self.ordered.len() as u32
    }

    pub(super) fn rewind(&mut self, mark: u32) {
        while self.mark() > mark {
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
        let tab = &self.book.tab;
        if let Some(storage) = &self.book.storage {
            if storage.active.borrow().is_none() {
                return;
            }
            if let Err(error) = write_next_number(&storage.store, self.next) {
                storage.error.replace(Some(error));
                return;
            }
            if let Some(refs) = storage.tabs.borrow_mut().get_mut(tab) {
                for id in self.ordered {
                    refs.insert(id, self.pending[&id]);
                }
            }
        } else {
            let refs = self.book.memory.entry(tab.clone()).or_default();
            refs.extend(self.pending);
        }
    }
}
