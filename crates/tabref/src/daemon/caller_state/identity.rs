use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::FileTypeExt;
use std::path::Path;

pub(crate) fn client_caller() -> Option<String> {
    if let Ok(caller) = std::env::var("TABREF_CALLER")
        && !caller.is_empty()
    {
        return Some(limit_caller(caller));
    }
    let session = rustix::process::getsid(None).ok();
    let tty = [0, 1, 2].into_iter().find_map(terminal_name);
    match (session, tty) {
        (Some(id), Some(tty)) => Some(format!("sid={};tty={tty}", id.as_raw_pid())),
        (Some(id), None) => Some(format!("sid={}", id.as_raw_pid())),
        (None, Some(tty)) => Some(format!("tty={tty}")),
        (None, None) => None,
    }
}

pub(super) fn limit_caller(caller: String) -> String {
    if caller.len() <= 128 {
        caller
    } else {
        let mut hasher = DefaultHasher::new();
        caller.hash(&mut hasher);
        format!("hash={:016x}", hasher.finish())
    }
}

fn terminal_name(fd: u8) -> Option<String> {
    ["/proc/self/fd", "/dev/fd"].into_iter().find_map(|dir| {
        let path = std::fs::read_link(Path::new(dir).join(fd.to_string())).ok()?;
        let name = path.to_str()?;
        if !name.starts_with("/dev/pts/") && !name.starts_with("/dev/tty") {
            return None;
        }
        std::fs::metadata(&path)
            .ok()?
            .file_type()
            .is_char_device()
            .then(|| name.to_owned())
    })
}
