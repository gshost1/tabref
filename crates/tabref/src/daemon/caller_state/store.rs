use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tabref_core::{AppError, Deadline, RefStore, create_private_dir, write_atomic};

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
    fn read(path: &Path, caller: &CallerId) -> Result<Option<(CallerState, bool)>, AppError> {
        match read_caller_bytes(path) {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(file) if file.caller == *caller => Ok(Some((file.state, false))),
                _ => Ok(Some((CallerState::default(), true))),
            },
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                Ok(Some((CallerState::default(), true)))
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
            if !self.state.evict_tab() || self.state.cursors.is_empty() {
                self.state = CallerState::default();
                return Ok(serde_json::to_vec(&self)?);
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct CallerStore {
    pub(super) store: RefStore,
}

#[derive(PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

pub(crate) struct CallerSnapshot {
    stamp: Option<Stamp>,
    pub(crate) state: CallerState,
    pub(crate) changed: bool,
    repair: bool,
}

fn stamp(path: &Path) -> io::Result<Option<Stamp>> {
    match path.metadata() {
        Ok(meta) => Ok(Some(Stamp {
            modified: meta.modified()?,
            len: meta.len(),
        })),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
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

    pub(crate) fn update<T>(
        &self,
        caller: &CallerId,
        apply: impl FnOnce(&mut CallerState) -> (T, bool),
    ) -> Result<T, AppError> {
        self.update_locked(caller, None, |path| read_state(path, caller), apply)
    }

    pub(crate) fn snapshot(&self, caller: &CallerId) -> Result<CallerSnapshot, AppError> {
        let path = self.path(caller);
        let stamp = stamp(&path)?;
        let (state, repair) = CallerFile::read(&path, caller)?.unwrap_or_default();
        Ok(CallerSnapshot {
            stamp,
            state,
            changed: false,
            repair,
        })
    }

    pub(crate) fn save(
        &self,
        caller: &CallerId,
        deadline: Deadline,
        snapshot: CallerSnapshot,
        replay: impl FnOnce(&mut CallerState) -> bool,
    ) -> Result<(), AppError> {
        if !snapshot.changed && !snapshot.repair {
            return Ok(());
        }
        self.update_locked(
            caller,
            Some(deadline),
            |path| {
                let current = stamp(path)?;
                if current == snapshot.stamp {
                    return Ok(LockedState {
                        exists: current.is_some(),
                        state: snapshot.state,
                        repair: snapshot.changed || snapshot.repair,
                    });
                }
                let mut fresh = read_state(path, caller)?;
                fresh.repair |= replay(&mut fresh.state);
                Ok(fresh)
            },
            |_| ((), false),
        )
    }

    fn update_locked<T>(
        &self,
        caller: &CallerId,
        deadline: Option<Deadline>,
        read: impl FnOnce(&Path) -> Result<LockedState, AppError>,
        apply: impl FnOnce(&mut CallerState) -> (T, bool),
    ) -> Result<T, AppError> {
        remove_if_exists(&self.store.base_dir().join(OLD_STATE))?;
        let folder = self.folder();
        create_private_dir(&folder)?;
        let path = self.path(caller);
        let lock_path = path.with_extension("lock");
        let directory = lock_file(&folder.join("directory.lock"))?;
        let _caller_lock = lock_caller(&directory, &lock_path, deadline)?;
        let LockedState {
            exists,
            mut state,
            repair,
        } = read(&path)?;
        let (result, changed) = apply(&mut state);
        if changed || repair {
            let bytes = CallerFile {
                caller: caller.clone(),
                state,
            }
            .fit()?;
            if exists {
                write_atomic(&path, &bytes)?;
            } else {
                write_new_caller(&directory, &folder, &path, &bytes, deadline)?;
            }
        } else if !exists {
            lock_until(&directory, deadline, false)?;
            remove_if_exists(&lock_path)?;
        }
        Ok(result)
    }
}

#[derive(Default)]
struct LockedState {
    exists: bool,
    state: CallerState,
    repair: bool,
}

fn read_state(path: &Path, caller: &CallerId) -> Result<LockedState, AppError> {
    Ok(CallerFile::read(path, caller)?
        .map(|(state, repair)| LockedState {
            exists: true,
            state,
            repair,
        })
        .unwrap_or_default())
}

fn read_caller_bytes(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let size = file.metadata()?.len();
    if size > MAX_STATE_BYTES {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.take(MAX_STATE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

fn lock_caller(
    directory: &File,
    path: &Path,
    deadline: Option<Deadline>,
) -> Result<File, AppError> {
    loop {
        lock_until(directory, deadline, true)?;
        let caller = lock_file(path)?;
        let acquired = caller.try_lock();
        directory.unlock()?;
        match acquired {
            Ok(()) => return Ok(caller),
            Err(TryLockError::WouldBlock) => lock_until(&caller, deadline, false)?,
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
}

fn lock_until(file: &File, deadline: Option<Deadline>, shared: bool) -> Result<(), AppError> {
    let Some(deadline) = deadline else {
        return if shared {
            file.lock_shared().map_err(Into::into)
        } else {
            file.lock().map_err(Into::into)
        };
    };
    loop {
        match if shared {
            file.try_lock_shared()
        } else {
            file.try_lock()
        } {
            Ok(()) => return Ok(()),
            Err(TryLockError::Error(error)) => return Err(error.into()),
            Err(TryLockError::WouldBlock) if deadline.is_expired() => {
                return Err(deadline.timeout_error());
            }
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(deadline.remaining().min(Duration::from_millis(5)));
                if deadline.is_expired() {
                    return Err(deadline.timeout_error());
                }
            }
        }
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

fn write_new_caller(
    directory: &File,
    folder: &Path,
    path: &Path,
    bytes: &[u8],
    deadline: Option<Deadline>,
) -> Result<(), AppError> {
    loop {
        lock_until(directory, deadline, false)?;
        if let Some(wait) = evict_for_new_caller(folder)? {
            directory.unlock()?;
            lock_until(&wait, deadline, false)?;
        } else {
            return Ok(write_atomic(path, bytes)?);
        }
    }
}

fn evict_for_new_caller(folder: &Path) -> io::Result<Option<File>> {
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
        let lock = lock_file(&path.with_extension("lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(Some(lock)),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        fs::remove_file(&path)?;
        remove_if_exists(&path.with_extension("lock"))?;
    }
    Ok(None)
}
