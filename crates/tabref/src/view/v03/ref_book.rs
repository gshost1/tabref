use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs::File;

use tabref_core::contract::{Block, Control, Item, NodeId, PageModel};
use tabref_core::{AppError, RefStore};

use super::counter::book::{RefIndex, parse_number, read_book_state, tab_key, write_book_state};
use super::counter::{lock_numbering, lock_state, next_number, write_next_number};

const CAPACITY: usize = 5_000;

type Entry = (NodeId, Option<String>);
type Entries = Vec<(u32, Entry)>;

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

#[derive(Default)]
struct TabRefs {
    by_node: HashMap<NodeId, u32>,
    entries: HashMap<u32, Entry>,
    order: Vec<u32>,
    printed: Vec<u32>,
    changed: bool,
    added: bool,
}

impl TabRefs {
    fn load(store: &RefStore, key: &str) -> Result<Self, AppError> {
        let rows: Entries = read_book_state(store, key)?.unwrap_or_default();
        let mut refs = Self::default();
        for (number, entry) in rows {
            refs.by_node.insert(entry.0, number);
            refs.entries.insert(number, entry);
            refs.order.push(number);
        }
        Ok(refs)
    }

    fn insert(&mut self, id: NodeId, number: u32) {
        self.by_node.insert(id, number);
        self.entries.insert(number, (id, None));
        self.order.push(number);
        self.added = true;
        self.changed = true;
    }

    fn remember(&mut self, control: &Control) {
        if let Some(&number) = self.by_node.get(&control.id)
            && let Some((_, identity)) = self.entries.get_mut(&number)
        {
            let token = super::tokens::retired_token(control, Some(number));
            if identity.as_deref() != Some(token.as_str()) {
                *identity = Some(token);
                self.changed = true;
            }
            self.printed.push(number);
        }
    }

    fn touch_printed(&mut self) {
        let mut seen = HashSet::new();
        self.printed.reverse();
        self.printed.retain(|number| seen.insert(*number));
        self.printed.reverse();
        if !self.order.ends_with(&self.printed) {
            self.order.retain(|number| !seen.contains(number));
            self.order.append(&mut self.printed);
            self.changed = true;
        }
        self.printed.clear();
    }

    fn save(&mut self, store: &RefStore, tab: &str) -> Result<(), AppError> {
        self.touch_printed();
        if !self.changed {
            return Ok(());
        }
        let excess = self.order.len().saturating_sub(CAPACITY);
        for number in self.order.drain(..excess) {
            if let Some((node, _)) = self.entries.remove(&number) {
                self.by_node.remove(&node);
            }
        }
        let entries: Vec<_> = self.order.iter().map(|n| (n, &self.entries[n])).collect();
        if self.added {
            let _lock = lock_numbering(store).ok();
            let mut index = RefIndex::load(store)?;
            index.replace_tab(tab, self.order.clone());
            write_book_state(store, &tab_key(tab), &entries)?;
            index.save(store)?;
        } else {
            write_book_state(store, &tab_key(tab), &entries)?;
        }
        self.changed = false;
        self.added = false;
        Ok(())
    }
}

struct Storage {
    store: RefStore,
    tabs: RefCell<HashMap<String, TabRefs>>,
    index: RefCell<Option<RefIndex>>,
    active: RefCell<Option<File>>,
    error: RefCell<Option<AppError>>,
}

impl Storage {
    /// Hold the tab lock across numbering and printing. The session lock
    /// is nested inside it only when accessing the shared counter or index.
    fn begin(&self, tab: &str) -> Result<(), AppError> {
        if self.active.borrow().is_none() {
            let key = tab_key(tab);
            let lock = lock_state(&self.store, &format!("{key}.lock"))?;
            let refs = TabRefs::load(&self.store, &key)?;
            self.tabs.borrow_mut().insert(tab.to_owned(), refs);
            self.active.replace(Some(lock));
        }
        Ok(())
    }

    fn flush(&self, tab: &str) {
        if let Some(_lock) = self.active.take()
            && let Some(refs) = self.tabs.borrow_mut().get_mut(tab)
        {
            let changed_membership = refs.added;
            if let Err(error) = refs.save(&self.store, tab) {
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
        let refs = TabRefs::load(&self.store, &tab_key(tab)).unwrap_or_default();
        let result = read(&refs);
        tabs.insert(tab.to_owned(), refs);
        result
    }

    fn owner_tab(&self, number: u32) -> Option<String> {
        self.index
            .borrow_mut()
            .get_or_insert_with(|| RefIndex::load(&self.store).unwrap_or_default())
            .owner(number)
    }
}

pub(crate) struct RefBook {
    storage: Option<Storage>,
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
            tab: tab.to_owned(),
            next,
            memory,
        }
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
        if let Some(storage) = &self.storage
            && let Some(refs) = storage.tabs.borrow_mut().get_mut(tab)
        {
            refs.remember(control);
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
        let lock = self.storage.as_ref().and_then(|storage| {
            if let Err(error) = storage.begin(&self.tab) {
                storage.error.replace(Some(error));
            }
            let lock = lock_numbering(&storage.store).ok();
            self.next = self.next.max(next_number(&storage.store));
            lock
        });
        let next = self.next;
        Numbering {
            book: self,
            _lock: lock,
            next,
            pending: HashMap::new(),
            ordered: Vec::new(),
        }
    }

    fn flush(&self) {
        if let Some(storage) = &self.storage {
            storage.flush(&self.tab);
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
    _lock: Option<File>,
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
        let tab = &self.book.tab;
        if let Some(storage) = &self.book.storage {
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
