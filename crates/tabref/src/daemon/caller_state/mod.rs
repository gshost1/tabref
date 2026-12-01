#![allow(dead_code, reason = "The 0.3 command wiring follows separately")]

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::ErrorKind;

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, RefStore, create_private_dir, read_bounded, write_atomic};

#[cfg(unix)]
mod identity;
mod notes;

pub(crate) use crate::view::v03::reply::Cursor;
#[cfg(unix)]
pub(crate) use identity::client_caller;
pub(crate) use notes::{NoteReceipt, NoteStep, NoteTooLong};

const STATE: &str = "callers-v03.json";
const LOCK: &str = "callers-v03.lock";
const MAX_CALLERS: usize = 64;
const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(crate) struct CallerId(pub(crate) String);

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct CallerState {
    pub(crate) cursors: BTreeMap<String, Cursor>,
    pub(crate) notes: Vec<String>,
    last_used: usize,
}

#[derive(Debug)]
pub(crate) struct CallerStore {
    store: RefStore,
}

impl CallerStore {
    pub(crate) fn new(store: RefStore) -> Self {
        Self { store }
    }

    pub(crate) fn read(&self, caller: &CallerId) -> Result<CallerState, AppError> {
        self.update(caller, |state| (state.clone(), false))
    }

    pub(crate) fn commit_after_success(
        &self,
        caller: &CallerId,
        tab: &str,
        before: Option<&Cursor>,
        after: Cursor,
    ) -> Result<bool, AppError> {
        self.update(caller, |state| {
            if state.cursors.get(tab) != before {
                return (false, false);
            }
            state.cursors.insert(tab.to_owned(), after);
            (true, true)
        })
    }

    pub(crate) fn apply_note(
        &self,
        caller: &CallerId,
        step: NoteStep,
    ) -> Result<Result<NoteReceipt, NoteTooLong>, AppError> {
        self.update(caller, |state| {
            let result = step.apply(&mut state.notes);
            let changed = result.is_ok();
            (result, changed)
        })
    }

    fn read_all(&self) -> Result<(BTreeMap<String, CallerState>, bool), AppError> {
        match read_bounded(&self.store.base_dir().join(STATE), MAX_STATE_BYTES) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)
                .map_or_else(|_| (BTreeMap::new(), true), |states| (states, false))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok((BTreeMap::new(), false)),
            Err(error) if error.kind() == ErrorKind::InvalidData => Ok((BTreeMap::new(), true)),
            Err(error) => Err(error.into()),
        }
    }

    fn update<T>(
        &self,
        caller: &CallerId,
        apply: impl FnOnce(&mut CallerState) -> (T, bool),
    ) -> Result<T, AppError> {
        create_private_dir(self.store.base_dir())?;
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(self.store.base_dir().join(LOCK))?;
        lock.lock()?;
        let (mut states, rewrite) = self.read_all()?;
        let existing = states.remove(&caller.0);
        let present = existing.is_some();
        let mut state = existing.unwrap_or_default();
        let (result, changed) = apply(&mut state);
        if present || changed || rewrite {
            let mut ordered: Vec<_> = states.into_iter().collect();
            ordered.sort_by_key(|(_, state)| state.last_used);
            if present || changed {
                ordered.push((caller.0.clone(), state));
            }
            let retain_from = ordered.len().saturating_sub(MAX_CALLERS);
            let states: BTreeMap<_, _> = ordered
                .into_iter()
                .skip(retain_from)
                .enumerate()
                .map(|(rank, (id, mut state))| {
                    state.last_used = rank;
                    (id, state)
                })
                .collect();
            let bytes = serde_json::to_vec(&states)?;
            if bytes.len() as u64 > MAX_STATE_BYTES {
                return Err(std::io::Error::new(
                    ErrorKind::InvalidData,
                    "caller state exceeds size limit",
                )
                .into());
            }
            write_atomic(&self.store.base_dir().join(STATE), &bytes)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
