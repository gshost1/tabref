use std::fs;
use std::path::PathBuf;
use std::process::Command;

use super::{harness, live, serve};
use crate::common::Harness;

fn detached(harness: &Harness, args: &[&str]) -> serde_json::Value {
    let output = Command::new("setsid")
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
        .env_remove("TABREF_CALLER")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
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
        samples.push((size, 2 * before, size));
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
