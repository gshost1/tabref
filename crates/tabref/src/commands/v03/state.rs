use std::cell::RefCell;
use std::fs::OpenOptions;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, Deadline, RefStore, create_private_dir, new_snapshot_id};

use crate::daemon::caller_state::{
    CallerId, CallerState, CallerStore, Cursor, NoteReceipt, NoteStep, NoteTooLong, local_caller,
};
use crate::session::Session;
use crate::view::v03::RefBook;

const ACTIVE: &str = "active";

#[derive(Deserialize, Serialize)]
struct Active {
    browser: String,
    generation: String,
}

pub(super) struct State {
    store: RefStore,
    callers: CallerStore,
    caller: CallerId,
    deadline: Deadline,
    command: RefCell<Option<CommandCaller>>,
    pub(super) include_json: bool,
}

#[derive(Default)]
struct CommandCaller {
    caller: CallerState,
    changed: bool,
    changes: Vec<CallerChange>,
}

enum CallerChange {
    Observe(String, SystemTime),
    Commit(String, Option<Cursor>, Cursor, SystemTime),
    Note(NoteStep),
}

impl CallerChange {
    fn replay(self, caller: &mut CallerState) -> bool {
        match self {
            Self::Observe(tab, now) => caller.observe_tab(&tab, now),
            Self::Commit(tab, before, after, now) => {
                caller.commit(&tab, before.as_ref(), after, now).1
            }
            Self::Note(step) => caller.apply_note(step).1,
        }
    }
}

impl State {
    pub(super) fn open(
        session: &Session,
        caller: Option<CallerId>,
        include_json: bool,
    ) -> Result<Self, AppError> {
        let root = session.store().base_dir().join("surface-v03");
        let browser = session.endpoint().websocket_url.as_url();
        let browser = format!(
            "{:016x}",
            browser
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash
                    ^ u64::from(byte))
                .wrapping_mul(0x0100_0000_01b3),)
        );
        create_private_dir(&root)?;
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(root.join("lock"))?;
        lock.lock()?;
        let parent = RefStore::new(root);
        let current = parent
            .read_state(ACTIVE)
            .and_then(|json| serde_json::from_str::<Active>(&json).ok())
            .filter(|active| active.browser == browser && valid_generation(&active.generation));
        let generation = if let Some(active) = current {
            active.generation
        } else {
            let active = Active {
                browser,
                generation: new_snapshot_id(),
            };
            parent.write_state(ACTIVE, &serde_json::to_string(&active)?)?;
            active.generation
        };
        let store = RefStore::new(parent.base_dir().join(generation));
        Ok(Self {
            callers: CallerStore::new(store.clone()),
            store,
            caller: caller.unwrap_or_else(local_caller),
            deadline: session.deadline(),
            command: RefCell::new(None),
            include_json,
        })
    }

    pub(super) fn refs(&self, tab: &str) -> RefBook {
        RefBook::open(self.store.clone(), tab)
    }

    /// Nested steps share the command's cached state. Lock only to publish it,
    /// replaying changes against the latest file if another command saved first.
    pub(super) fn with_caller<T>(
        &self,
        run: impl FnOnce() -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        if self.command.borrow().is_some() {
            return run();
        }
        let mut snapshot = self.callers.snapshot(&self.caller)?;
        self.command.replace(Some(CommandCaller {
            caller: std::mem::take(&mut snapshot.state),
            ..CommandCaller::default()
        }));
        let result = run();
        let command = self.command.take().unwrap_or_default();
        snapshot.state = command.caller;
        snapshot.changed = command.changed;
        self.callers
            .save(&self.caller, self.deadline, snapshot, |caller| {
                command
                    .changes
                    .into_iter()
                    .fold(false, |changed, edit| edit.replay(caller) || changed)
            })?;
        result
    }

    pub(super) fn notes(&self) -> Result<Vec<String>, AppError> {
        if let Some(command) = self.command.borrow().as_ref() {
            return Ok(command.caller.notes.clone());
        }
        Ok(self.callers.snapshot(&self.caller)?.state.notes)
    }

    pub(super) fn apply_note(
        &self,
        step: NoteStep,
    ) -> Result<Result<NoteReceipt, NoteTooLong>, AppError> {
        if let Some(command) = self.command.borrow_mut().as_mut() {
            let (receipt, changed) = command.caller.apply_note(step.clone());
            command.changed |= changed;
            if receipt.is_ok() {
                command.changes.push(CallerChange::Note(step));
            }
            return Ok(receipt);
        }
        self.with_caller(|| self.apply_note(step))
    }

    pub(super) fn read(&self, tab: &str) -> Result<CallerState, AppError> {
        if let Some(command) = self.command.borrow_mut().as_mut() {
            let now = SystemTime::now();
            command.changed |= command.caller.observe_tab(tab, now);
            command
                .changes
                .push(CallerChange::Observe(tab.to_owned(), now));
            return Ok(command.caller.clone());
        }
        self.with_caller(|| self.read(tab))
    }

    pub(super) fn commit(
        &self,
        tab: &str,
        before: &CallerState,
        after: Cursor,
    ) -> Result<(), AppError> {
        if let Some(command) = self.command.borrow_mut().as_mut() {
            let now = SystemTime::now();
            let before = before.cursors.get(tab);
            let (accepted, changed) = command.caller.commit(tab, before, after.clone(), now);
            command.changed |= changed;
            if accepted {
                command.changes.push(CallerChange::Commit(
                    tab.to_owned(),
                    before.cloned(),
                    after,
                    now,
                ));
            }
            return Ok(());
        }
        self.with_caller(|| self.commit(tab, before, after))
    }
}

fn valid_generation(generation: &str) -> bool {
    !generation.is_empty() && generation.bytes().all(|byte| byte.is_ascii_alphanumeric())
}
