use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, RefStore, create_private_dir, read_bounded, write_atomic};

use super::{CallerId, CallerState, caller_hash};

pub(super) const OLD_STATE: &str = "callers-v03.json";
pub(super) const MAX_CALLERS: usize = 32;
pub(super) const MAX_TABS: usize = 16;
pub(super) const MAX_STATE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
pub(super) struct CallerFile {
    pub(super) caller: CallerId,
    pub(super) state: CallerState,
}

impl CallerFile {
    fn read(path: &Path, caller: &CallerId) -> Result<(CallerState, bool), AppError> {
        match read_bounded(path, MAX_STATE_BYTES) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(file) if file.caller == *caller => Ok((file.state, false)),
                Ok(_) => Err(AppError::internal("0.3 caller id hash collision")),
                Err(_) => Ok((CallerState::default(), true)),
            },
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                Ok((CallerState::default(), true))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn fit(mut self) -> Result<Vec<u8>, AppError> {
        while self.state.cursors.len() > MAX_TABS && self.state.evict_tab() {}
        loop {
            let bytes = serde_json::to_vec(&self)?;
            if bytes.len() as u64 <= MAX_STATE_BYTES {
                return Ok(bytes);
            }
            if !self.state.evict_tab() {
                return Err(AppError::internal("0.3 caller state is too large"));
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct CallerStore {
    pub(super) store: RefStore,
}

impl CallerStore {
    pub(crate) fn new(store: RefStore) -> Self {
        Self { store }
    }

    pub(super) fn has_storage(&self) -> io::Result<bool> {
        Ok(self.folder().try_exists()? || self.store.base_dir().join(OLD_STATE).try_exists()?)
    }

    pub(super) fn folder(&self) -> PathBuf {
        self.store.base_dir().join("callers")
    }

    pub(super) fn path(&self, caller: &CallerId) -> PathBuf {
        self.folder()
            .join(format!("{:016x}.json", caller_hash(&caller.0)))
    }

    pub(super) fn update<T>(
        &self,
        caller: &CallerId,
        apply: impl FnOnce(&mut CallerState) -> (T, bool),
    ) -> Result<T, AppError> {
        remove_if_exists(&self.store.base_dir().join(OLD_STATE))?;
        let folder = self.folder();
        create_private_dir(&folder)?;
        let path = self.path(caller);
        let directory_lock = lock_file(&folder.join("directory.lock"))?;
        directory_lock.lock_shared()?;
        if !path.try_exists()? {
            directory_lock.unlock()?;
            directory_lock.lock()?;
            if !path.try_exists()? {
                let mut state = CallerState::default();
                let (result, changed) = apply(&mut state);
                if changed {
                    let bytes = CallerFile {
                        caller: caller.clone(),
                        state,
                    }
                    .fit()?;
                    evict_for_new_caller(&folder)?;
                    write_atomic(&path, &bytes)?;
                }
                return Ok(result);
            }
        }
        let caller_lock = lock_file(&path.with_extension("lock"))?;
        caller_lock.lock()?;
        let (mut state, repair) = CallerFile::read(&path, caller)?;
        let (result, changed) = apply(&mut state);
        if changed || repair {
            let bytes = CallerFile {
                caller: caller.clone(),
                state,
            }
            .fit()?;
            write_atomic(&path, &bytes)?;
        }
        Ok(result)
    }
}

fn lock_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn evict_for_new_caller(folder: &Path) -> io::Result<()> {
    let mut callers = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| {
                    stem.len() == 16 && stem.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
        {
            callers.push((path.metadata()?.modified()?, path));
        }
    }
    callers.sort_unstable();
    let excess = (callers.len() + 1).saturating_sub(MAX_CALLERS);
    for (_, path) in callers.into_iter().take(excess) {
        fs::remove_file(&path)?;
        remove_if_exists(&path.with_extension("lock"))?;
    }
    Ok(())
}
