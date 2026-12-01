use std::fs::{self, File, Metadata, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tabref_core::{
    AppError, Deadline, RefStore, create_private_dir, read_bounded_file, write_atomic_with_mtime,
};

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
    fn fit(mut self) -> Result<(Vec<u8>, Option<SystemTime>), AppError> {
        while self.state.cursors.len() > MAX_TABS && self.state.evict_tab() {}
        loop {
            let bytes = serde_json::to_vec(&self)?;
            if bytes.len() as u64 <= MAX_STATE_BYTES {
                return Ok((bytes, self.state.mtime()));
            }
            if !self.state.evict_tab() || self.state.cursors.is_empty() {
                self.state = CallerState::default();
                return Ok((serde_json::to_vec(&self)?, None));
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
    created: Option<SystemTime>,
    #[cfg(unix)]
    inode: (u64, u64),
}

pub(crate) struct CallerSnapshot {
    opened: Option<(File, Stamp)>,
    pub(crate) state: CallerState,
    pub(crate) changed: bool,
    repair: bool,
}

fn stamp(path: &Path) -> io::Result<Option<Stamp>> {
    match path.metadata() {
        Ok(meta) => Ok(Some(Stamp::new(&meta)?)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Stamp {
    fn new(meta: &Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            modified: meta.modified()?,
            len: meta.len(),
            created: meta.created().ok(),
            #[cfg(unix)]
            inode: (meta.dev(), meta.ino()),
        })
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
        let LockedState {
            opened,
            state,
            repair,
        } = read_state(&self.path(caller), caller)?;
        Ok(CallerSnapshot {
            opened,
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
        replay: impl FnOnce(&mut CallerState),
    ) -> Result<(), AppError> {
        if !snapshot.changed && !snapshot.repair {
            return Ok(());
        }
        self.update_locked(
            caller,
            Some(deadline),
            |path| {
                let current = stamp(path)?;
                if current.as_ref() == snapshot.opened.as_ref().map(|(_, stamp)| stamp) {
                    return Ok(LockedState {
                        opened: snapshot.opened,
                        state: snapshot.state,
                        repair: snapshot.repair,
                    });
                }
                let mut fresh = read_state(path, caller)?;
                replay(&mut fresh.state);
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
            opened,
            mut state,
            repair,
        } = read(&path)?;
        let (result, changed) = apply(&mut state);
        if state.content_changed || repair {
            let replacement = CallerFile {
                caller: caller.clone(),
                state,
            }
            .fit()?;
            if opened.is_some() {
                write_atomic_with_mtime(&path, &replacement.0, replacement.1)?;
            } else {
                write_new_caller(&directory, &folder, &path, replacement, deadline)?;
            }
        } else if let Some((file, stamp)) = opened {
            if let Some(time) = state.mtime().filter(|time| *time != stamp.modified) {
                file.set_modified(time)?;
            }
        } else if !changed {
            lock_until(&directory, deadline, false)?;
            remove_if_exists(&lock_path)?;
        }
        Ok(result)
    }
}

#[derive(Default)]
struct LockedState {
    opened: Option<(File, Stamp)>,
    state: CallerState,
    repair: bool,
}

fn read_state(path: &Path, caller: &CallerId) -> Result<LockedState, AppError> {
    let mut options = OpenOptions::new();
    options.read(true).write(cfg!(windows));
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(LockedState::default()),
        Err(error) => return Err(error.into()),
    };
    let meta = file.metadata()?;
    let stamp = Stamp::new(&meta)?;
    let parsed = match read_bounded_file(&file, Some(&meta), MAX_STATE_BYTES) {
        Ok(bytes) => serde_json::from_slice::<CallerFile>(&bytes)
            .ok()
            .filter(|file| file.caller == *caller),
        Err(error) if error.kind() == ErrorKind::InvalidData => None,
        Err(error) => return Err(error.into()),
    };
    let repair = parsed.is_none();
    let mut state = parsed.map_or_else(CallerState::default, |file| file.state);
    state.load_mtime(stamp.modified);
    Ok(LockedState {
        opened: Some((file, stamp)),
        state,
        repair,
    })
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
    replacement: (Vec<u8>, Option<SystemTime>),
    deadline: Option<Deadline>,
) -> Result<(), AppError> {
    loop {
        lock_until(directory, deadline, false)?;
        if let Some(wait) = evict_for_new_caller(folder)? {
            directory.unlock()?;
            lock_until(&wait, deadline, false)?;
        } else {
            return Ok(write_atomic_with_mtime(
                path,
                &replacement.0,
                replacement.1,
            )?);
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
