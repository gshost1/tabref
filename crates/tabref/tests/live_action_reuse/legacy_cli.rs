use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use super::Proxy;

pub(super) fn call(
    binary: &OsStr,
    home: &Path,
    proxy: &Proxy,
    args: &[&str],
    input: &str,
) -> Output {
    let timeout = if args.first() == Some(&"--timeout") {
        &[][..]
    } else {
        &["--timeout", "30000"][..]
    };
    let mut child = Command::new(binary)
        .args(["--cdp", &proxy.endpoint])
        .args(timeout)
        .args(args)
        .env("TABREF_HOME", home)
        .env_remove("TABREF_REFS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

pub(super) fn checked(result: Output, args: &[&str]) -> Output {
    assert!(
        result.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    result
}
