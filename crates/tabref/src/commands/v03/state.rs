use std::cell::RefCell;
use std::fs::OpenOptions;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, RefStore, create_private_dir, new_snapshot_id};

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
    command: RefCell<Option<CommandCaller>>,
    pub(super) include_json: bool,
}

#[derive(Default)]
struct CommandCaller {
    caller: CallerState,
    changed: bool,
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
            command: RefCell::new(None),
            include_json,
        })
    }

    pub(super) fn refs(&self, tab: &str) -> RefBook {
        RefBook::open(self.store.clone(), tab)
    }

    pub(super) fn with_caller<T>(
        &self,
        run: impl FnOnce() -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        self.callers.update(&self.caller, |caller| {
            self.command.replace(Some(CommandCaller {
                caller: std::mem::take(caller),
                changed: false,
            }));
            let result = run();
            let command = self.command.take().unwrap_or_default();
            *caller = command.caller;
            (result, command.changed)
        })?
    }

    pub(super) fn notes(&self) -> Result<Vec<String>, AppError> {
        if let Some(command) = self.command.borrow().as_ref() {
            return Ok(command.caller.notes.clone());
        }
        Ok(self.callers.read(&self.caller)?.notes)
    }

    pub(super) fn apply_note(
        &self,
        step: NoteStep,
    ) -> Result<Result<NoteReceipt, NoteTooLong>, AppError> {
        if let Some(command) = self.command.borrow_mut().as_mut() {
            let (receipt, changed) = command.caller.apply_note(step);
            command.changed |= changed;
            return Ok(receipt);
        }
        self.callers.apply_note(&self.caller, step)
    }

    pub(super) fn read(&self, tab: &str) -> Result<CallerState, AppError> {
        if let Some(command) = self.command.borrow_mut().as_mut() {
            command.changed |= command.caller.observe_tab(tab, SystemTime::now());
            return Ok(command.caller.clone());
        }
        self.callers.read_for_tab(&self.caller, tab)
    }

    pub(super) fn commit(
        &self,
        tab: &str,
        before: &CallerState,
        after: Cursor,
    ) -> Result<(), AppError> {
        if let Some(command) = self.command.borrow_mut().as_mut() {
            let (_, changed) =
                command
                    .caller
                    .commit(tab, before.cursors.get(tab), after, SystemTime::now());
            command.changed |= changed;
            return Ok(());
        }
        self.callers
            .commit_after_success(&self.caller, tab, before.cursors.get(tab), after)?;
        Ok(())
    }
}

fn valid_generation(generation: &str) -> bool {
    !generation.is_empty() && generation.bytes().all(|byte| byte.is_ascii_alphanumeric())
}
