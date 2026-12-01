use std::os::unix::fs::FileTypeExt;
use std::path::Path;

#[cfg(target_os = "linux")]
pub(super) fn controlling_tty() -> Option<String> {
    use std::os::unix::fs::MetadataExt;

    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let (_, fields) = stat.rsplit_once(')')?;
    let encoded_dev = fields.split_whitespace().nth(4)?.parse::<i32>().ok()? as u32;
    if encoded_dev == 0 {
        return None;
    }
    let major = (encoded_dev >> 8) & 0xfff;
    let minor = (encoded_dev & 0xff) | ((encoded_dev >> 12) & 0xfff00);
    let device = rustix::fs::makedev(major, minor);
    let matches_device = |path: &Path| {
        std::fs::metadata(path)
            .is_ok_and(|meta| meta.file_type().is_char_device() && meta.rdev() == device)
    };
    let pty = format!("/dev/pts/{minor}");
    if matches_device(Path::new(&pty)) {
        return Some(pty);
    }
    std::fs::read_dir("/dev")
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.file_name().is_some_and(|name| name != "tty") && matches_device(path))
        .and_then(|path| path.into_os_string().into_string().ok())
}

#[cfg(not(target_os = "linux"))]
pub(super) fn controlling_tty() -> Option<String> {
    let output = std::process::Command::new("/bin/ps")
        .args(["-p", &std::process::id().to_string(), "-o", "tty="])
        .output()
        .ok()?;
    let name = std::str::from_utf8(&output.stdout).ok()?.trim();
    if !output.status.success() || name.is_empty() || name.starts_with('?') {
        return None;
    }
    let path = Path::new("/dev").join(name);
    std::fs::metadata(&path)
        .ok()?
        .file_type()
        .is_char_device()
        .then(|| path.to_string_lossy().into_owned())
}
