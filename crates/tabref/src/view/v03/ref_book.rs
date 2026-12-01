use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::fs::File;

use tabref_core::contract::{Block, Control, Item, NodeId, PageModel};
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
        let (owner, id) = self.owner(reference)?;
        if owner == tab {
            Ok(id)
        } else {
            Err(RefError::RefOtherTab)
        }
    }

    pub(crate) fn owner(&self, reference: &str) -> Result<(String, NodeId), RefError> {
        let number = parse_number(reference).ok_or(RefError::Malformed)?;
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
        Ok((owner.to_owned(), id))
    }

    pub(crate) fn printed_token(&self, reference: &str) -> Option<String> {
        self.store
            .as_ref()?
            .read_state(&token_key(parse_number(reference)?))
    }

    pub(crate) fn remember_printed(&self, model: &PageModel, ids: &[NodeId], full: bool) {
        fn visit(
            book: &RefBook,
            model: &PageModel,
            block: &Block,
            ids: &HashSet<NodeId>,
            full: bool,
        ) {
            for item in &block.items {
                match item {
                    Item::Block(child) => visit(book, model, child, ids, full),
                    Item::Control(control) if ids.contains(&control.id) => {
                        book.remember_control(control, &model.tab, &model.url, full);
                    }
                    _ => {}
                }
            }
        }
        if self.store.is_some() {
            let ids = ids.iter().copied().collect();
            for block in [&model.dialogs, &model.body] {
                visit(self, model, block, &ids, full);
            }
        }
    }

    pub(crate) fn remember_control(&self, control: &Control, tab: &str, url: &str, full: bool) {
        if let Some(store) = &self.store
            && let Some(number) = self.number(tab, control.id)
        {
            let key = token_key(number);
            let token = super::tokens::control_token(control, Some(number), url, full);
            if store.read_state(&key).as_deref() != Some(token.text.as_str()) {
                let _ = store.write_state(&key, &token.text);
            }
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
        let lock = self.store.as_ref().and_then(|store| {
            let lock = lock_numbering(store).ok();
            self.next = self.next.max(next_number(store));
            lock
        });
        let next = self.next;
        Numbering {
            book: self,
            _lock: lock,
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
    _lock: Option<File>,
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

fn parse_number(reference: &str) -> Option<u32> {
    reference
        .strip_prefix('e')
        .filter(|digits| {
            !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit())
        })?
        .parse()
        .ok()
}

fn token_key(number: u32) -> String {
    format!("refs-v03-token-{number}")
}

fn node_key(tab: &str, id: NodeId) -> String {
    let mut key = String::from("refs-v03-tab-");
    for byte in tab.bytes() {
        let _ = write!(key, "{byte:02x}");
    }
    let _ = write!(key, "-{}", id.0);
    key
}
