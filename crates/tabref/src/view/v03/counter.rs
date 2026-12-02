use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io;

use serde::{Serialize, de::DeserializeOwned};
use tabref_core::{
    AppError, DeliverySemantics, RefStore, create_private_dir, read_bounded, write_atomic,
};

const NEXT_NUMBER: &str = "refs-next";
const NEXT_NUMBER_LOCK: &str = "refs-next.lock";

pub(crate) const MAX_REF_NUMBER: u32 = 10_000_000;

pub(crate) fn allocate<T>(
    store: &RefStore,
    reserve: impl FnOnce(&mut u32) -> T,
) -> Result<T, AppError> {
    let _lock = lock_numbering(store).ok();
    let stored = book::prepare_allocation(store, 1)?;
    if stored > MAX_REF_NUMBER {
        return Err(counter_exhausted());
    }
    let mut next = stored;
    let result = reserve(&mut next);
    if next > MAX_REF_NUMBER + 1 {
        return Err(counter_exhausted());
    }
    write_next_number(store, stored.max(next))?;
    Ok(result)
}

fn counter_exhausted() -> AppError {
    AppError::internal(format!(
        "ref counter exhausted: all {MAX_REF_NUMBER} refs have been allocated"
    ))
    .with_details(serde_json::json!({ "kind": "ref_counter_exhausted" }))
    .with_disposition(DeliverySemantics::not_delivered())
}

pub(super) fn lock_numbering(store: &RefStore) -> Result<File, AppError> {
    lock_state(store, NEXT_NUMBER_LOCK)
}

pub(super) fn lock_state(store: &RefStore, name: &str) -> Result<File, AppError> {
    create_private_dir(store.base_dir())?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options.open(store.base_dir().join(name))?;
    lock.lock()?;
    Ok(lock)
}

fn raw_next_number(store: &RefStore) -> Option<u32> {
    store
        .read_state(NEXT_NUMBER)
        .and_then(|text| text.trim().parse().ok())
}

pub(crate) fn stored_next_number(store: &RefStore) -> Option<u32> {
    raw_next_number(store).filter(|next| (1..=MAX_REF_NUMBER + 1).contains(next))
}

pub(crate) fn stored_next_watermark(store: &RefStore) -> Option<u32> {
    raw_next_number(store).filter(|next| *next > 0)
}

pub(crate) fn next_number(store: &RefStore) -> u32 {
    stored_next_watermark(store).unwrap_or(1)
}

pub(crate) fn write_next_number(store: &RefStore, next: u32) -> Result<(), AppError> {
    store.write_state(NEXT_NUMBER, &next.to_string())
}

pub(crate) fn tab_key(tab: &str) -> String {
    let mut key = String::from("refs-v03-book-");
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

fn read_book_bytes(store: &RefStore, key: &str) -> Result<Option<Vec<u8>>, AppError> {
    #[cfg(test)]
    BOOK_IO.set((BOOK_IO.get().0 + 1, BOOK_IO.get().1));
    match read_bounded(&store.base_dir().join(key), book::MAX_BOOK_BYTES) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn write_book_state(
    store: &RefStore,
    key: &str,
    value: &impl Serialize,
) -> Result<(), AppError> {
    #[cfg(test)]
    BOOK_IO.set((BOOK_IO.get().0, BOOK_IO.get().1 + 1));
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() as u64 > book::MAX_BOOK_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "ref book is too large").into());
    }
    write_atomic(&store.base_dir().join(key), &bytes)?;
    Ok(())
}

#[cfg_attr(
    test,
    allow(
        dead_code,
        unused_imports,
        reason = "The standalone counter test does not use the ref book"
    )
)]
#[path = "ref_book_counter.rs"]
pub(super) mod book;
