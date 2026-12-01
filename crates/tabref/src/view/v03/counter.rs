use std::fs::{File, OpenOptions};

use tabref_core::{AppError, RefStore};

const NEXT_NUMBER: &str = "refs-next";

pub(crate) fn lock_counter(store: &RefStore) -> Result<File, AppError> {
    tabref_core::create_private_dir(store.base_dir())?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(store.base_dir().join("refs-next.lock"))?;
    file.lock()?;
    Ok(file)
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
