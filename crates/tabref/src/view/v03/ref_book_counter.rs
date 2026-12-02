use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;

use serde::{Deserialize, Serialize};
use tabref_core::contract::NodeId;
use tabref_core::{AppError, RefStore};

#[cfg(test)]
pub(crate) use super::BOOK_IO;
use super::{
    MAX_REF_NUMBER, lock_numbering, read_book_bytes, stored_next_number, write_next_number,
};
pub(crate) use super::{read_book_state, tab_key, write_book_state};

pub(crate) const MAX_BOOK_BYTES: u64 = 64 * 1024 * 1024;
const INDEX: &str = "refs-v03-index";
const BOOK_PREFIX: &str = "refs-v03-book-";
const CAPACITY: usize = 5_000;

pub(crate) type Entry = (NodeId, Option<String>);
type Entries = Vec<(i128, Entry)>;
type RawIndex = BTreeMap<String, Vec<i128>>;
type BookFiles = Vec<(String, String)>;

#[derive(Deserialize)]
struct BookRows {
    next: u32,
    entries: Entries,
}

#[derive(Serialize)]
struct BookFile<'a> {
    next: u32,
    entries: &'a [(&'a u32, &'a Entry)],
}

#[derive(Default, Serialize)]
#[serde(transparent)]
pub(crate) struct RefIndex(BTreeMap<String, Vec<u32>>);

impl RefIndex {
    pub(crate) fn load_readonly(store: &RefStore) -> Self {
        let Ok(Some(index)) = read_book_state::<RawIndex>(store, INDEX) else {
            return Self::default();
        };
        let mut output = BTreeMap::new();
        let mut seen = HashSet::new();
        for (tab, numbers) in index {
            let mut valid: Vec<_> = numbers
                .into_iter()
                .filter_map(valid_ref)
                .filter(|&number| seen.insert(number))
                .collect();
            valid.sort_unstable();
            if valid.len() > CAPACITY {
                valid.drain(..valid.len() - CAPACITY);
            }
            if !valid.is_empty() {
                output.insert(tab, valid);
            }
        }
        Self(output)
    }

    pub(crate) fn owner(&self, number: u32) -> Option<String> {
        self.0
            .iter()
            .find(|(_, numbers)| numbers.binary_search(&number).is_ok())
            .map(|(tab, _)| tab.clone())
    }

    pub(crate) fn replace_tab(&mut self, store: &RefStore, tab: &str, mut numbers: Vec<u32>) {
        self.0
            .retain(|id, _| id != tab && store.base_dir().join(tab_key(id)).is_file());
        numbers.sort_unstable();
        if !numbers.is_empty() {
            let claimed: HashSet<_> = numbers.iter().copied().collect();
            self.0.retain(|_, old| {
                old.retain(|number| !claimed.contains(number));
                !old.is_empty()
            });
            self.0.insert(tab.to_owned(), numbers);
        }
    }

    pub(crate) fn save(&self, store: &RefStore) -> Result<(), AppError> {
        write_book_state(store, INDEX, self)
    }
}

fn valid_ref(number: i128) -> Option<u32> {
    u32::try_from(number)
        .ok()
        .filter(|number| (1..=MAX_REF_NUMBER).contains(number))
}

fn valid_ref_below(number: i128, upper: u32) -> Option<u32> {
    valid_ref(number).filter(|&number| number < upper)
}

fn decode_tab_key(name: &str) -> Option<String> {
    let hex = name.strip_prefix(BOOK_PREFIX)?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let bytes = (0..hex.len() / 2)
        .map(|index| u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let tab = String::from_utf8(bytes).ok()?;
    (tab_key(&tab) == name).then_some(tab)
}

fn book_files(store: &RefStore) -> Result<BookFiles, AppError> {
    let entries = match fs::read_dir(store.base_dir()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut books = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if let Some(tab) = decode_tab_key(name) {
            books.push((name.to_owned(), tab));
        }
    }
    books.sort_unstable();
    Ok(books)
}

fn has_any_book_file(store: &RefStore) -> Result<bool, AppError> {
    Ok(!book_files(store)?.is_empty())
}

pub(crate) fn prepare_allocation(store: &RefStore, tab_floor: u32) -> Result<u32, AppError> {
    let (next, _, _) = validate_or_recover(store, tab_floor, true)?;
    Ok(next)
}

fn validate_or_recover(
    store: &RefStore,
    min_floor: u32,
    persist_index: bool,
) -> Result<(u32, RefIndex, bool), AppError> {
    let stored = stored_next_number(store);
    let raw_index = read_book_state::<RawIndex>(store, INDEX);
    let missing_index = matches!(&raw_index, Ok(None));
    if stored.is_none() && missing_index && !has_any_book_file(store)? {
        let next = min_floor.max(1);
        if store.base_dir().join("refs-next").exists() || min_floor > 1 {
            write_next_number(store, next)?;
        }
        return Ok((next, RefIndex::default(), false));
    }
    if let Some(next) = stored.filter(|next| *next >= min_floor) {
        match raw_index {
            Ok(Some(raw)) => {
                if let Some(index) = parse_clean_index(raw, next) {
                    return Ok((next, index, false));
                }
            }
            Ok(None) if !has_any_book_file(store)? => {
                return Ok((next, RefIndex::default(), false));
            }
            _ => {}
        }
    }
    let (next, index) = rebuild_from_books(store, min_floor, stored, persist_index)?;
    Ok((next, index, true))
}

fn parse_clean_index(raw: RawIndex, next: u32) -> Option<RefIndex> {
    let mut output = BTreeMap::new();
    let mut seen = HashSet::new();
    for (tab, numbers) in raw {
        if numbers.is_empty() || numbers.len() > CAPACITY {
            return None;
        }
        let mut valid: Vec<_> = numbers
            .into_iter()
            .map(|number| valid_ref_below(number, next))
            .collect::<Option<_>>()?;
        if !valid.iter().all(|number| seen.insert(*number)) {
            return None;
        }
        valid.sort_unstable();
        output.insert(tab, valid);
    }
    Some(RefIndex(output))
}

fn rebuild_from_books(
    store: &RefStore,
    min_floor: u32,
    valid_stored: Option<u32>,
    persist_index: bool,
) -> Result<(u32, RefIndex), AppError> {
    let mut floor = min_floor.max(1);
    let mut rebuilt = BTreeMap::new();
    let mut seen = HashSet::new();
    for (book, tab) in book_files(store)? {
        let Ok(Some(rows)) = load_tab_rows(store, &book) else {
            continue;
        };
        let refs = TabRefs::from_rows(rows);
        floor = floor.max(refs.entry_floor());
        let mut numbers: Vec<_> = refs.entries.keys().copied().collect();
        numbers.sort_unstable();
        numbers.retain(|number| seen.insert(*number));
        if !numbers.is_empty() {
            rebuilt.insert(tab, numbers);
        }
    }
    let recovered = floor.min(MAX_REF_NUMBER + 1).max(valid_stored.unwrap_or(1));
    write_next_number(store, recovered)?;
    let index = RefIndex(rebuilt);
    if persist_index {
        let _ = index.save(store);
    }
    Ok((recovered, index))
}

#[derive(Default)]
pub(crate) struct TabRefs {
    pub(crate) by_node: HashMap<NodeId, u32>,
    pub(crate) entries: HashMap<u32, Entry>,
    order: Vec<u32>,
    printed: Vec<u32>,
    changed: bool,
    pub(crate) added: bool,
    damaged: bool,
    next: u32,
}

impl TabRefs {
    pub(crate) fn load(store: &RefStore, key: &str) -> Self {
        let Ok(rows) = load_tab_rows(store, key) else {
            return Self {
                changed: true,
                added: true,
                damaged: true,
                ..Self::default()
            };
        };
        rows.map_or_else(Self::default, Self::from_rows)
    }

    fn from_rows(rows: BookRows) -> Self {
        let valid_next = (1..=MAX_REF_NUMBER + 1).contains(&rows.next);
        let upper = valid_next
            .then_some(rows.next)
            .unwrap_or(MAX_REF_NUMBER + 1);
        let mut refs = Self {
            next: rows.next,
            ..Self::default()
        };
        for (number, entry) in rows.entries {
            if let Some(number) = valid_ref_below(number, upper)
                && !refs.entries.contains_key(&number)
                && !refs.by_node.contains_key(&entry.0)
            {
                refs.by_node.insert(entry.0, number);
                refs.entries.insert(number, entry);
                refs.order.push(number);
            } else {
                refs.changed = true;
                refs.added = true;
            }
        }
        if refs.order.len() > CAPACITY {
            refs.changed = true;
            refs.added = true;
            refs.evict();
        }
        if !valid_next {
            refs.next = refs.entry_floor();
            refs.changed = true;
            refs.added = true;
        }
        refs
    }

    pub(crate) fn entry_floor(&self) -> u32 {
        self.entries.keys().copied().max().map_or(1, |n| n + 1)
    }

    pub(crate) fn insert(&mut self, id: NodeId, number: u32) {
        self.next = self.next.max(number.saturating_add(1));
        self.by_node.insert(id, number);
        self.entries.insert(number, (id, None));
        self.order.push(number);
        self.added = true;
        self.changed = true;
    }

    pub(crate) fn remember(&mut self, id: NodeId, token: impl FnOnce(u32) -> String) {
        if let Some(&number) = self.by_node.get(&id)
            && let Some((_, identity)) = self.entries.get_mut(&number)
        {
            let token = token(number);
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

    fn evict(&mut self) {
        let excess = self.order.len().saturating_sub(CAPACITY);
        for number in self.order.drain(..excess) {
            if let Some((node, _)) = self.entries.remove(&number) {
                self.by_node.remove(&node);
            }
        }
    }

    pub(crate) fn save(&mut self, store: &RefStore, tab: &str) -> Result<(), AppError> {
        self.touch_printed();
        if !self.changed {
            return Ok(());
        }
        self.evict();
        let entries: Vec<_> = self
            .order
            .iter()
            .filter_map(|number| self.entries.get(number).map(|entry| (number, entry)))
            .collect();
        let floor = self.entry_floor();
        let _lock = lock_numbering(store).ok();
        let (_, mut index, repaired) = validate_or_recover(store, floor, false)?;
        self.next = self.next.max(floor);
        let book = BookFile {
            next: self.next,
            entries: &entries,
        };
        if let Err(error) = write_book_state(store, &tab_key(tab), &book) {
            return if self.damaged { Ok(()) } else { Err(error) };
        }
        if self.added || repaired {
            let numbers = entries.iter().map(|(number, _)| **number).collect();
            index.replace_tab(store, tab, numbers);
            if let Err(error) = index.save(store)
                && self.added
            {
                return Err(error);
            }
        }
        self.changed = false;
        self.added = false;
        self.damaged = false;
        Ok(())
    }
}

fn load_tab_rows(store: &RefStore, key: &str) -> Result<Option<BookRows>, AppError> {
    let Some(bytes) = read_book_bytes(store, key)? else {
        return Ok(None);
    };
    let rows = if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'[') {
        BookRows {
            entries: serde_json::from_slice(&bytes)?,
            next: stored_next_number(store).unwrap_or(MAX_REF_NUMBER + 1),
        }
    } else {
        serde_json::from_slice(&bytes)?
    };
    Ok(Some(rows))
}

pub(crate) fn parse_number(reference: &str) -> Option<u32> {
    reference
        .strip_prefix('e')
        .filter(|digits| {
            !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit())
        })?
        .parse()
        .ok()
}
