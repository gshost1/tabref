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
pub(crate) use notes::{NoteReceipt, NoteStep, NoteTooLong};

const STATE: &str = "callers-v03.json";
const LOCK: &str = "callers-v03.lock";
const MAX_CALLERS: usize = 64;
const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(crate) struct CallerId(pub(crate) String);

impl CallerId {
    pub(crate) fn resolved(value: Option<String>) -> Self {
        Self(value.unwrap_or_else(|| "local".to_owned()))
    }
}

#[cfg(test)]
#[test]
fn client_resolution_without_identity_uses_local() {
    assert_eq!(CallerId::resolved(None), CallerId("local".into()));
    assert_eq!(
        CallerId::resolved(Some("sid=123".into())),
        CallerId("sid=123".into())
    );
}

pub(crate) fn local_caller() -> CallerId {
    #[cfg(unix)]
    let value = identity::client_caller();
    #[cfg(not(unix))]
    let value = std::env::var("TABREF_CALLER")
        .ok()
        .filter(|value| !value.is_empty())
        .map(limit_caller);
    CallerId::resolved(value)
}

pub(super) fn limit_caller(caller: String) -> String {
    if caller.len() <= 128 {
        return caller;
    }
    let hash = caller
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("hash={hash:016x}")
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct CallerState {
    pub(crate) cursors: BTreeMap<String, Cursor>,
    pub(crate) notes: Vec<String>,
    last_used: usize,
    tabs_by_use: Vec<String>,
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

    pub(crate) fn read_for_tab(
        &self,
        caller: &CallerId,
        tab: &str,
    ) -> Result<CallerState, AppError> {
        self.update(caller, |state| {
            if state.cursors.contains_key(tab) {
                state.touch_tab(tab);
            }
            (state.clone(), false)
        })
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
            state.touch_tab(tab);
            (true, true)
        })
    }

    pub(crate) fn apply_note(
        &self,
        caller: &CallerId,
        step: NoteStep,
    ) -> Result<Result<NoteReceipt, NoteTooLong>, AppError> {
        if step == NoteStep::Clear && !self.store.base_dir().join(STATE).try_exists()? {
            return Ok(step.apply(&mut Vec::new()));
        }
        self.update(caller, |state| {
            let had_notes = !state.notes.is_empty();
            let result = step.apply(&mut state.notes);
            let changed = result.is_ok() && (had_notes || !state.notes.is_empty());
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
            let bytes = fit_state(ordered, MAX_STATE_BYTES)?;
            write_atomic(&self.store.base_dir().join(STATE), &bytes)?;
        }
        Ok(result)
    }
}

impl CallerState {
    fn touch_tab(&mut self, tab: &str) {
        self.tabs_by_use.retain(|id| id != tab);
        self.tabs_by_use.push(tab.to_owned());
    }

    fn evict_tab(&mut self) -> bool {
        let Some(tab) = self
            .cursors
            .keys()
            .find(|tab| !self.tabs_by_use.contains(tab))
            .or_else(|| self.tabs_by_use.first())
            .cloned()
        else {
            return false;
        };
        self.cursors.remove(&tab);
        self.tabs_by_use.retain(|id| id != &tab);
        true
    }
}

fn fit_state(mut ordered: Vec<(String, CallerState)>, limit: u64) -> Result<Vec<u8>, AppError> {
    let excess = ordered.len().saturating_sub(MAX_CALLERS);
    ordered.drain(..excess);
    for (rank, (_, state)) in ordered.iter_mut().enumerate() {
        state.last_used = rank;
    }
    loop {
        let bytes = serde_json::to_vec(
            &ordered
                .iter()
                .map(|(id, state)| (id, state))
                .collect::<BTreeMap<_, _>>(),
        )?;
        if bytes.len() as u64 <= limit || ordered.is_empty() {
            return Ok(bytes);
        }
        if ordered.len() > 1
            || ordered
                .first_mut()
                .is_some_and(|(_, state)| !state.evict_tab())
        {
            ordered.remove(0);
        }
    }
}

#[cfg(test)]
mod tests;
