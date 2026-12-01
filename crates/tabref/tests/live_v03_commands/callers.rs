use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use super::{harness, live, serve};
use crate::common::Harness;

fn detached(harness: &Harness, args: &[&str]) -> serde_json::Value {
    let output = detached_command(harness, args).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn detached_command(harness: &Harness, args: &[&str]) -> Command {
    let mut command = Command::new("setsid");
    command
        .args([
            "--wait",
            env!("CARGO_BIN_EXE_tabref"),
            "--format",
            "0.3",
            "--json",
            "--cdp",
        ])
        .arg(harness.browser.port.to_string())
        .args(args)
        .env("TABREF_HOME", &harness.home)
        .env_remove("TABREF_CALLER");
    command
}

fn generation(harness: &Harness) -> PathBuf {
    let surface = harness.home.join("surface-v03");
    let active: serde_json::Value =
        serde_json::from_slice(&fs::read(surface.join("active")).unwrap()).unwrap();
    surface.join(active["generation"].as_str().unwrap())
}

fn only_caller_file(harness: &Harness) -> PathBuf {
    let files = fs::read_dir(generation(harness).join("callers"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 1, "{files:?}");
    files.into_iter().next().unwrap()
}

#[test]
fn detached_processes_share_the_default_callers_cursor() {
    if !live() {
        return;
    }
    let harness = harness("v03-detached-caller");
    let port = serve(&[("/", "<button>Save</button>")]);
    detached(&harness, &["open", &format!("http://127.0.0.1:{port}/")]);
    detached(&harness, &["see"]);
    let action = detached(&harness, &["do", "click button \"Save\""]);
    let text = action["text"].as_str().unwrap();
    assert!(text.contains("ok click"), "{text}");
    assert!(!text.contains("first look"), "{text}");
    let state: serde_json::Value =
        serde_json::from_slice(&fs::read(only_caller_file(&harness)).unwrap()).unwrap();
    assert_eq!(state["caller"], "default");
    assert_eq!(state["state"]["cursors"].as_object().unwrap().len(), 1);
}

#[test]
fn forty_five_detached_sees_keep_caller_state_io_flat() {
    if !live() {
        return;
    }
    let harness = harness("v03-flat-caller-io");
    let page = (0..350)
        .map(|i| format!("<button>Item {i}</button>"))
        .collect::<String>();
    let port = serve(&[("/", &page)]);
    detached(&harness, &["open", &format!("http://127.0.0.1:{port}/")]);
    let path = only_caller_file(&harness);
    let mut size = fs::metadata(&path).unwrap().len();
    let mut samples = Vec::new();
    for _ in 0..45 {
        let before = size;
        detached(&harness, &["see", "--full"]);
        assert_eq!(only_caller_file(&harness), path);
        size = fs::metadata(&path).unwrap().len();
        samples.push((size, before, size));
    }
    let baseline = samples[0].0;
    for &(size, read_bound, write_bound) in &samples[1..] {
        assert!(size.abs_diff(baseline) <= 16, "{samples:?}");
        assert!(
            read_bound <= 64 * 1024 && write_bound <= 32 * 1024,
            "{samples:?}"
        );
    }
    println!(
        "45 sees: file {} -> {} bytes; max caller-file read/write bounds {}/{} bytes",
        baseline,
        size,
        samples.iter().map(|sample| sample.1).max().unwrap(),
        samples.iter().map(|sample| sample.2).max().unwrap()
    );
}

#[test]
fn a_wait_on_one_tab_does_not_block_the_same_callers_see_on_another() {
    if !live() {
        return;
    }
    let harness = harness("v03-parallel-caller-tabs");
    let port = serve(&[("/", "<title>Parallel tabs</title><p>Hello</p>")]);
    let url = format!("http://127.0.0.1:{port}/");
    detached(&harness, &["open", &url]);
    detached(&harness, &["open", "--new-tab", &url]);
    let mut waiting = detached_command(
        &harness,
        &[
            "--timeout",
            "5000",
            "--tab",
            "0",
            "do",
            "wait --text absent",
        ],
    )
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .spawn()
    .unwrap();
    std::thread::sleep(Duration::from_secs(1));
    let start = Instant::now();
    let seen = detached_command(&harness, &["--tab", "1", "see"])
        .output()
        .unwrap();
    let elapsed = start.elapsed();
    let still_waiting = waiting.try_wait().unwrap().is_none();
    waiting.wait().unwrap();
    assert!(seen.status.success(), "{seen:?}");
    assert!(
        still_waiting && elapsed < Duration::from_secs(2),
        "see took {elapsed:?}"
    );
}

#[test]
fn a_blocked_caller_file_lock_respects_the_command_timeout() {
    if !live() {
        return;
    }
    let harness = harness("v03-caller-lock-timeout");
    let port = serve(&[("/", "<p>Hello</p>")]);
    detached(&harness, &["open", &format!("http://127.0.0.1:{port}/")]);
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(only_caller_file(&harness).with_extension("lock"))
        .unwrap();
    lock.lock().unwrap();
    let start = Instant::now();
    let run = detached_command(&harness, &["--timeout", "1000", "do", "note held"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        drop(lock);
    });
    let output = run.wait_with_output().unwrap();
    let elapsed = start.elapsed();
    releaser.join().unwrap();
    assert!(!output.status.success(), "{output:?}");
    let body: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(body["error"]["code"], "TIMEOUT", "{body}");
    assert_eq!(body["error"]["details"]["timeout_ms"], 1000, "{body}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}
