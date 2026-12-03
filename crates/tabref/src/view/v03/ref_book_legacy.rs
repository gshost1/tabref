use std::fs;
use std::io::ErrorKind;

use tabref_core::{AppError, RefMap, RefStore, read_bounded};

use super::MAX_REF_NUMBER;

const MAX_REFMAP_BYTES: u64 = 8 * 1024 * 1024;

pub(crate) fn recovery_floor(store: &RefStore) -> Result<u32, AppError> {
    let entries = match fs::read_dir(store.base_dir().join("snapshots")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(1),
        Err(_) => return Err(super::counter_exhausted()),
    };
    let mut floor = 1;
    for entry in entries {
        let entry = entry.map_err(|_| super::counter_exhausted())?;
        let kind = entry.file_type().map_err(|_| super::counter_exhausted())?;
        if !kind.is_dir() {
            return Err(super::counter_exhausted());
        }
        let path = entry.path().join("refmap.json");
        let bytes =
            read_bounded(&path, MAX_REFMAP_BYTES).map_err(|_| super::counter_exhausted())?;
        let map: RefMap = serde_json::from_slice(&bytes).map_err(|_| super::counter_exhausted())?;
        floor = floor.max(next_after_len(map.len()));
    }
    Ok(floor)
}

fn next_after_len(len: usize) -> u32 {
    u32::try_from(len)
        .unwrap_or(MAX_REF_NUMBER)
        .min(MAX_REF_NUMBER)
        + 1
}
