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
        serde_json::from_slice(&fs::read(generation(&harness).join("callers-v03.json")).unwrap())
            .unwrap();
    assert_eq!(
        state.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["default"]
    );
}
