use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tabref_core::contract::NodeId;
use tabref_core::{AppError, RefStore, write_atomic};

use super::{lock_numbering, next_number, stored_next_number, write_next_number};

pub(crate) const MAX_BOOK_BYTES: u64 = 64 * 1024 * 1024;
const INDEX: &str = "refs-v03-index";
const BOOK_PREFIX: &str = "refs-v03-book-";
const CAPACITY: usize = 5_000;

pub(crate) type Entry = (NodeId, Option<String>);
type Entries = Vec<(i128, Entry)>;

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
    pub(crate) fn load(store: &RefStore, numbering_locked: bool) -> (Self, bool) {
        let Ok(index) = read_book_state::<BTreeMap<String, Vec<i128>>>(store, INDEX) else {
            return (Self::default(), true);
        };
        let Some(index) = index else {
            return (Self::default(), false);
        };
        let raw_next = index
            .values()
            .flatten()
            .map(|&number| number_next(number))
            .max()
            .unwrap_or(1);
        let mut next = next_number(store);
        if next < raw_next {
            let _lock = (!numbering_locked)
                .then(|| lock_numbering(store).ok())
                .flatten();
            next = recover_next_number_from(store, raw_next, false).unwrap_or(raw_next);
        }
        let mut output = BTreeMap::new();
        let mut seen = HashSet::new();
        let mut repaired = false;
        for (tab, numbers) in index {
            let count = numbers.len();
            let mut valid: Vec<_> = numbers
                .into_iter()
                .filter_map(|n| valid_number(n, next))
                .filter(|&n| seen.insert(n))
                .collect();
            valid.sort_unstable();
            if valid.len() > CAPACITY {
                valid.drain(..valid.len() - CAPACITY);
            }
            repaired |= valid.is_empty() || count != valid.len();
            if !valid.is_empty() {
                output.insert(tab, valid);
            }
        }
        (Self(output), repaired)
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
                old.retain(|n| !claimed.contains(n));
                !old.is_empty()
            });
            self.0.insert(tab.to_owned(), numbers);
        }
    }

    pub(crate) fn save(&self, store: &RefStore) -> Result<(), AppError> {
        write_book_state(store, INDEX, self)
    }
}

fn valid_number(number: i128, next: u32) -> Option<u32> {
    u32::try_from(number).ok().filter(|&n| n > 0 && n < next)
}

fn book_file(name: &str) -> bool {
    let Some(hex) = name.strip_prefix(BOOK_PREFIX) else {
        return false;
    };
    hex.len() % 2 == 0 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn number_next(number: i128) -> u32 {
    u32::try_from(number)
        .ok()
        .filter(|&n| n > 0 && n < u32::MAX)
        .map_or(1, |n| n + 1)
}

pub(crate) fn recover_next_number(store: &RefStore, minimum: u32) -> Result<u32, AppError> {
    recover_next_number_from(store, minimum, true)
}

fn recover_next_number_from(
    store: &RefStore,
    minimum: u32,
    read_index: bool,
) -> Result<u32, AppError> {
    let mut next = minimum.max(next_number(store));
    let mut index = false;
    let mut books = Vec::new();
    let entries = match std::fs::read_dir(store.base_dir()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            write_next_number(store, next)?;
            return Ok(next);
        }
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == INDEX {
            index = true;
        } else if book_file(name) && entry.file_type()?.is_file() {
            books.push(name.to_owned());
        }
    }
    if read_index
        && index
        && let Ok(Some(raw)) = read_book_state::<BTreeMap<String, Vec<i128>>>(store, INDEX)
    {
        for number in raw.values().flatten() {
            next = next.max(number_next(*number));
        }
    }
    for book in books {
        if let Ok(Some(rows)) = load_tab_rows(store, &book) {
            next = next.max(rows.next);
            for (number, _) in rows.entries {
                next = next.max(number_next(number));
            }
        }
    }
    write_next_number(store, next)?;
    Ok(next)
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
    pub(crate) next: u32,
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
        let (next, rows) = match rows {
            Some(BookRows { next, entries }) => (next, entries),
            None => return Self::default(),
        };
        let mut refs = Self {
            next,
            ..Self::default()
        };
        for (number, entry) in rows {
            if let Some(number) = valid_number(number, next)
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
        refs
    }

    pub(crate) fn insert(&mut self, id: NodeId, number: u32) {
        self.next = self.next.max(number + 1);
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
            .filter_map(|n| self.entries.get(n).map(|entry| (n, entry)))
            .collect();
        let _lock = lock_numbering(store).ok();
        if stored_next_number(store).is_none_or(|next| next < self.next) {
            recover_next_number(store, self.next)?;
        }
        let (mut index, repair_index) = RefIndex::load(store, true);
        let book = BookFile {
            next: self.next,
            entries: &entries,
        };
        if let Err(error) = write_book_state(store, &tab_key(tab), &book) {
            return if self.damaged { Ok(()) } else { Err(error) };
        }
        if self.added || repair_index {
            index.replace_tab(store, tab, entries.iter().map(|(n, _)| **n).collect());
            if let Err(error) = index.save(store)
                && !repair_index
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

#[cfg(test)]
std::thread_local! {
    pub(crate) static BOOK_IO: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

pub(crate) fn read_book_state<T: DeserializeOwned>(
    store: &RefStore,
    key: &str,
) -> Result<Option<T>, AppError> {
    read_book_bytes(store, key)?
        .map(|bytes| serde_json::from_slice(&bytes).map_err(AppError::from))
        .transpose()
}

fn load_tab_rows(store: &RefStore, key: &str) -> Result<Option<BookRows>, AppError> {
    let Some(bytes) = read_book_bytes(store, key)? else {
        return Ok(None);
    };
    let rows = if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'[') {
        BookRows {
            entries: serde_json::from_slice(&bytes)?,
            next: next_number(store),
        }
    } else {
        serde_json::from_slice(&bytes)?
    };
    Ok(Some(rows))
}

fn read_book_bytes(store: &RefStore, key: &str) -> Result<Option<Vec<u8>>, AppError> {
    #[cfg(test)]
    BOOK_IO.set((BOOK_IO.get().0 + 1, BOOK_IO.get().1));
    let mut file = match File::open(store.base_dir().join(key)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let size = file.metadata()?.len();
    check_size(size)?;
    let mut bytes = vec![0; size as usize];
    file.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

pub(crate) fn write_book_state(
    store: &RefStore,
    key: &str,
    value: &impl Serialize,
) -> Result<(), AppError> {
    #[cfg(test)]
    BOOK_IO.set((BOOK_IO.get().0, BOOK_IO.get().1 + 1));
    let bytes = serde_json::to_vec(value)?;
    check_size(bytes.len() as u64)?;
    write_atomic(&store.base_dir().join(key), &bytes)?;
    Ok(())
}

fn check_size(size: u64) -> Result<(), AppError> {
    if size > MAX_BOOK_BYTES {
        Err(io::Error::new(io::ErrorKind::InvalidData, "ref book is too large").into())
    } else {
        Ok(())
    }
}

pub(crate) fn tab_key(tab: &str) -> String {
    let mut key = String::from(BOOK_PREFIX);
    for byte in tab.bytes() {
        let _ = write!(key, "{byte:02x}");
    }
    key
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
