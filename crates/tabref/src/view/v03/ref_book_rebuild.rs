use std::collections::{BTreeMap, HashSet};

use tabref_core::{AppError, RefStore};

use super::super::{legacy, stored_next_number, write_next_number};
use super::{
    CAPACITY, INDEX, RawIndex, RefIndex, TabRefs, book_files, has_any_book_file, load_tab_rows,
    valid_ref, valid_ref_below,
};

pub(super) fn validate_or_recover(
    store: &RefStore,
    min_floor: u32,
    persist_index: bool,
) -> Result<(u32, RefIndex, bool), AppError> {
    let stored = stored_next_number(store);
    let raw_index = super::read_book_state::<RawIndex>(store, INDEX);
    let missing_index = matches!(&raw_index, Ok(None));
    let index_floor = raw_index
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map_or(1, |raw| readable_index_floor(raw, stored));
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
    let legacy_floor = legacy::recovery_floor(store)?;
    if stored.is_none() && missing_index && legacy_floor == 1 && !has_any_book_file(store)? {
        let next = min_floor.max(1);
        if store.base_dir().join("refs-next").exists() || min_floor > 1 {
            write_next_number(store, next)?;
        }
        return Ok((next, RefIndex::default(), false));
    }
    let floors = Floors {
        minimum: min_floor,
        index: index_floor,
        legacy: legacy_floor,
    };
    let (next, index) = rebuild_from_books(store, stored, persist_index, floors)?;
    Ok((next, index, true))
}

fn readable_index_floor(raw: &RawIndex, stored: Option<u32>) -> u32 {
    raw.values()
        .flatten()
        .filter_map(|number| match stored {
            Some(next) => valid_ref_below(*number, next),
            None => valid_ref(*number),
        })
        .max()
        .map_or(1, |number| number + 1)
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

struct Floors {
    minimum: u32,
    index: u32,
    legacy: u32,
}

fn rebuild_from_books(
    store: &RefStore,
    stored: Option<u32>,
    persist_index: bool,
    floors: Floors,
) -> Result<(u32, RefIndex), AppError> {
    let mut floor = floors.minimum.max(1).max(floors.index).max(floors.legacy);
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
    let recovered = floor
        .min(super::MAX_REF_NUMBER + 1)
        .max(stored.unwrap_or(1));
    write_next_number(store, recovered)?;
    let index = RefIndex(rebuilt);
    if persist_index {
        let _ = index.save(store);
    }
    Ok((recovered, index))
}
