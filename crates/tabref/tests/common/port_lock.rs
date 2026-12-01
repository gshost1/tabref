use std::fs::{File, OpenOptions};
use std::path::Path;

pub fn lock_9222() -> File {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("tabref-test-9222.lock");
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .expect("open the test port 9222 lock file");
    file.lock().expect("lock test port 9222");
    file
}
