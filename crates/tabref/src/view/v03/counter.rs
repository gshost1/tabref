use std::fs::{File, OpenOptions};

use tabref_core::{AppError, RefStore, create_private_dir};

const NEXT_NUMBER: &str = "refs-next";
const NEXT_NUMBER_LOCK: &str = "refs-next.lock";

pub(crate) fn allocate<T>(
    store: &RefStore,
    reserve: impl FnOnce(&mut u32) -> T,
) -> Result<T, AppError> {
    let _lock = lock_numbering(store).ok();
    let stored = next_number(store);
    let mut next = stored;
    let result = reserve(&mut next);
    write_next_number(store, stored.max(next))?;
    Ok(result)
}

pub(super) fn lock_numbering(store: &RefStore) -> Result<File, AppError> {
    lock_state(store, NEXT_NUMBER_LOCK)
}

pub(super) fn lock_state(store: &RefStore, name: &str) -> Result<File, AppError> {
    create_private_dir(store.base_dir())?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options.open(store.base_dir().join(name))?;
    lock.lock()?;
    Ok(lock)
}

pub(crate) fn next_number(store: &RefStore) -> u32 {
    store
        .read_state(NEXT_NUMBER)
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(1)
}

pub(crate) fn write_next_number(store: &RefStore, next: u32) -> Result<(), AppError> {
    store.write_state(NEXT_NUMBER, &next.to_string())
}

#[cfg_attr(
    test,
    allow(
        dead_code,
        reason = "The standalone counter test does not use the ref book"
    )
)]
pub(super) mod book {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    use std::fs::File;
    use std::io::{self, Read};

    use serde::{Deserialize, Serialize, de::DeserializeOwned};
    use tabref_core::{AppError, RefStore, write_atomic};

    const MAX_BOOK_BYTES: u64 = 64 * 1024 * 1024;
    const INDEX: &str = "refs-v03-index";

    #[derive(Default, Serialize, Deserialize)]
    #[serde(transparent)]
    pub(crate) struct RefIndex(BTreeMap<String, Vec<u32>>);

    impl RefIndex {
        pub(crate) fn load(store: &RefStore) -> Result<Self, AppError> {
            Ok(read_book_state(store, INDEX)?.unwrap_or_default())
        }

        pub(crate) fn owner(&self, number: u32) -> Option<String> {
            self.0
                .iter()
                .find(|(_, numbers)| numbers.binary_search(&number).is_ok())
                .map(|(tab, _)| tab.clone())
        }

        pub(crate) fn replace_tab(&mut self, tab: &str, mut numbers: Vec<u32>) {
            numbers.sort_unstable();
            self.0.insert(tab.to_owned(), numbers);
        }

        pub(crate) fn save(&self, store: &RefStore) -> Result<(), AppError> {
            write_book_state(store, INDEX, self)
        }
    }

    #[cfg(test)]
    std::thread_local! {
        pub(crate) static BOOK_IO: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    }

    pub(crate) fn read_book_state<T: DeserializeOwned>(
        store: &RefStore,
        key: &str,
    ) -> Result<Option<T>, AppError> {
        #[cfg(test)]
        BOOK_IO.set((BOOK_IO.get().0 + 1, BOOK_IO.get().1));
        let mut file = match File::open(store.base_dir().join(key)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let size = file.metadata()?.len();
        check_size(size)?;
        let mut bytes = vec![0; size as usize];
        file.read_exact(&mut bytes)?;
        Ok(Some(serde_json::from_slice(&bytes)?))
    }

    pub(crate) fn write_book_state(
        store: &RefStore,
        key: &str,
        value: &impl Serialize,
    ) -> Result<(), AppError> {
        #[cfg(test)]
        BOOK_IO.set((BOOK_IO.get().0, BOOK_IO.get().1 + 1));
        let bytes = serde_json::to_vec(value)?;
        check_size(bytes.len() as u64)?;
        write_atomic(&store.base_dir().join(key), &bytes)?;
        Ok(())
    }

    fn check_size(size: u64) -> Result<(), AppError> {
        if size > MAX_BOOK_BYTES {
            Err(io::Error::new(io::ErrorKind::InvalidData, "ref book is too large").into())
        } else {
            Ok(())
        }
    }

    pub(crate) fn tab_key(tab: &str) -> String {
        let mut key = String::from("refs-v03-book-");
        for byte in tab.bytes() {
            let _ = write!(key, "{byte:02x}");
        }
        key
    }

    pub(crate) fn parse_number(reference: &str) -> Option<u32> {
        reference
            .strip_prefix('e')
            .filter(|digits| {
                !digits.starts_with('0') && digits.bytes().all(|byte| byte.is_ascii_digit())
            })?
            .parse()
            .ok()
    }
}
