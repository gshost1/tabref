use std::fs::OpenOptions;

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, RefStore, create_private_dir, new_snapshot_id};

use crate::daemon::caller_state::{CallerId, CallerState, CallerStore, Cursor, local_caller};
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
    pub(super) callers: CallerStore,
    pub(super) caller: CallerId,
    pub(super) include_json: bool,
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
            include_json,
        })
    }

    pub(super) fn refs(&self, tab: &str) -> RefBook {
        RefBook::open(self.store.clone(), tab)
    }

    pub(super) fn read(&self, tab: &str) -> Result<CallerState, AppError> {
        self.callers.read_for_tab(&self.caller, tab)
    }

    pub(super) fn commit(
        &self,
        tab: &str,
        before: &CallerState,
        after: Cursor,
    ) -> Result<(), AppError> {
        self.callers
            .commit_after_success(&self.caller, tab, before.cursors.get(tab), after)?;
        Ok(())
    }
}

fn valid_generation(generation: &str) -> bool {
    !generation.is_empty() && generation.bytes().all(|byte| byte.is_ascii_alphanumeric())
}
