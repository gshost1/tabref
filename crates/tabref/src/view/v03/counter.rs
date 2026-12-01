use std::fs::{File, OpenOptions};

use tabref_core::{AppError, RefStore, create_private_dir};

const NEXT_NUMBER: &str = "refs-next";
const NEXT_NUMBER_LOCK: &str = "refs-next.lock";

pub(crate) fn allocate<T>(
    store: &RefStore,
    reserve: impl FnOnce(&mut u32) -> T,
) -> Result<T, AppError> {
    let _lock = lock_numbering(store).ok();
    let stored = next_number(store);
    let mut next = stored;
    let result = reserve(&mut next);
    write_next_number(store, stored.max(next))?;
    Ok(result)
}

pub(super) fn lock_numbering(store: &RefStore) -> Result<File, AppError> {
    create_private_dir(store.base_dir())?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options.open(store.base_dir().join(NEXT_NUMBER_LOCK))?;
    lock.lock()?;
    Ok(lock)
}

pub(crate) fn next_number(store: &RefStore) -> u32 {
    store
        .read_state(NEXT_NUMBER)
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(1)
}

pub(crate) fn write_next_number(store: &RefStore, next: u32) -> Result<(), AppError> {
    store.write_state(NEXT_NUMBER, &next.to_string())
}
