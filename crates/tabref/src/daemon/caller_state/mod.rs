#![allow(dead_code, reason = "The 0.3 command wiring follows separately")]

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, RefStore, create_private_dir, write_atomic};

#[cfg(unix)]
mod identity;
mod notes;

pub(crate) use crate::view::v03::reply::Cursor;
#[cfg(unix)]
pub(crate) use identity::client_caller;
pub(crate) use notes::{NoteReceipt, NoteStep, NoteTooLong};

const STATE: &str = "callers-v03.json";
const LOCK: &str = "callers-v03.lock";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(crate) struct CallerId(pub(crate) String);

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct CallerState {
    pub(crate) cursors: BTreeMap<String, Cursor>,
    pub(crate) notes: Vec<String>,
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
        Ok(self.read_all()?.remove(&caller.0).unwrap_or_default())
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

    fn read_all(&self) -> Result<BTreeMap<String, CallerState>, AppError> {
        match fs::read(self.store.base_dir().join(STATE)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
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
        let mut states = self.read_all()?;
        let (result, changed) = apply(states.entry(caller.0.clone()).or_default());
        if changed {
            write_atomic(
                &self.store.base_dir().join(STATE),
                &serde_json::to_vec(&states)?,
            )?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
