#![allow(dead_code, reason = "The 0.3 command wiring follows separately")]

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tabref_core::AppError;

#[cfg(unix)]
mod identity;
mod notes;
mod store;

pub(crate) use crate::view::v03::reply::Cursor;
pub(crate) use notes::{NoteReceipt, NoteStep, NoteTooLong};
pub(crate) use store::CallerStore;

const CURSOR_IDLE_LIMIT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub(crate) struct CallerId(pub(crate) String);

impl CallerId {
    pub(crate) fn resolved(value: Option<String>) -> Self {
        Self(value.unwrap_or_else(|| "default".to_owned()))
    }
}

pub(crate) fn local_caller() -> CallerId {
    resolve_local_caller(std::env::var("TABREF_CALLER").ok(), || {
        #[cfg(unix)]
        return identity::controlling_tty();
        #[cfg(not(unix))]
        None
    })
}

fn resolve_local_caller(
    override_id: Option<String>,
    tty: impl FnOnce() -> Option<String>,
) -> CallerId {
    CallerId::resolved(
        override_id
            .filter(|id| !id.trim().is_empty())
            .map(limit_caller)
            .or_else(|| tty().map(|tty| format!("tty={tty}"))),
    )
}

pub(super) fn limit_caller(caller: String) -> String {
    if caller.len() <= 128 {
        return caller;
    }
    format!("hash={:016x}", caller_hash(&caller))
}

fn caller_hash(caller: &str) -> u64 {
    caller
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct CallerState {
    pub(crate) cursors: BTreeMap<String, Cursor>,
    pub(crate) notes: Vec<String>,
    tabs_by_use: Vec<String>,
    last_used: BTreeMap<String, SystemTime>,
}

impl CallerStore {
    pub(crate) fn read(&self, caller: &CallerId) -> Result<CallerState, AppError> {
        self.update(caller, |state| (state.clone(), false))
    }

    pub(crate) fn read_for_tab(
        &self,
        caller: &CallerId,
        tab: &str,
    ) -> Result<CallerState, AppError> {
        self.read_for_tab_at(caller, tab, SystemTime::now)
    }

    fn read_for_tab_at(
        &self,
        caller: &CallerId,
        tab: &str,
        now: impl FnOnce() -> SystemTime,
    ) -> Result<CallerState, AppError> {
        self.update(caller, |state| {
            let now = now();
            let expired = state.expire_cursors(now);
            let touched = state.cursors.contains_key(tab) && state.touch_tab(tab, now);
            (state.clone(), expired || touched)
        })
    }

    pub(crate) fn commit_after_success(
        &self,
        caller: &CallerId,
        tab: &str,
        before: Option<&Cursor>,
        after: Cursor,
    ) -> Result<bool, AppError> {
        self.commit_after_success_at(caller, tab, (before, after), SystemTime::now)
    }

    fn commit_after_success_at(
        &self,
        caller: &CallerId,
        tab: &str,
        (before, after): (Option<&Cursor>, Cursor),
        now: impl FnOnce() -> SystemTime,
    ) -> Result<bool, AppError> {
        self.update(caller, |state| {
            if state.cursors.get(tab) != before {
                return (false, false);
            }
            state.cursors.insert(tab.to_owned(), after);
            state.touch_tab(tab, now());
            (true, true)
        })
    }

    pub(crate) fn apply_note(
        &self,
        caller: &CallerId,
        step: NoteStep,
    ) -> Result<Result<NoteReceipt, NoteTooLong>, AppError> {
        if step == NoteStep::Clear && !self.has_storage()? {
            return Ok(step.apply(&mut Vec::new()));
        }
        self.update(caller, |state| {
            let had_notes = !state.notes.is_empty();
            let result = step.apply(&mut state.notes);
            let changed = result.is_ok() && (had_notes || !state.notes.is_empty());
            (result, changed)
        })
    }
}

impl CallerState {
    fn expire_cursors(&mut self, now: SystemTime) -> bool {
        let before = self.cursors.len();
        self.cursors.retain(|tab, _| {
            self.last_used.get(tab).is_some_and(|used| {
                now.duration_since(*used).unwrap_or_default() <= CURSOR_IDLE_LIMIT
            })
        });
        self.tabs_by_use
            .retain(|tab| self.cursors.contains_key(tab));
        self.last_used
            .retain(|tab, _| self.cursors.contains_key(tab));
        self.cursors.len() != before
    }

    fn touch_tab(&mut self, tab: &str, now: SystemTime) -> bool {
        let changed = self.last_used.insert(tab.to_owned(), now) != Some(now);
        if self.tabs_by_use.last().is_some_and(|id| id == tab) {
            return changed;
        }
        self.tabs_by_use.retain(|id| id != tab);
        self.tabs_by_use.push(tab.to_owned());
        true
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
        self.last_used.remove(&tab);
        self.tabs_by_use.retain(|id| id != &tab);
        true
    }
}

#[cfg(test)]
mod tests;
