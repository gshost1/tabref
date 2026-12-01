//! Live runs proving no output prints what a password input holds: the
//! `do` failure view, action receipts, readings, waits, searches, change
//! reports and their `--json` forms. Opt-in:
//! `TABREF_LIVE=1 cargo test -p tabref --test live_password_hidden`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{Harness, Run, harness, live, serve};

const HIDDEN: &str = "••••••••";

const LOGIN: &str = r#"<!doctype html><title>Login</title><h1>Sign in</h1>
<form onsubmit="event.preventDefault()"><label>User <input name=user value="alice"></label>
<label>Password <input type=password name=pw></label>
<label>Old <input type=password name=old value="attrsecret9"></label>
<button type=button onclick="document.getElementById('more').hidden=false; document.getElementById('pin').value='4242secret'">More</button>
<div id=more hidden><label>PIN <input type=password id=pin></label></div>
<button>Sign in</button></form>"#;

const SECRETS: &[&str] = &["hunter", "attrsecret9", "4242secret", "xyz"];

fn site() -> (Harness, String) {
    let port = serve(&[("/login", LOGIN)]);
    let tabref = harness("password-hidden");
    let url = format!("http://127.0.0.1:{port}/login");
    tabref.ok(&["open", &url]);
    (tabref, url)
}

fn batch(tabref: &Harness, json: bool, steps: &str) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tabref"));
    command.args(["--cdp", &tabref.browser.port.to_string()]);
    if json {
        command.arg("--json");
    }
    let mut child = command
        .arg("do")
        .env("TABREF_HOME", &tabref.home)
        .env("TABREF_REFS", "long")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(steps.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    Run {
        ok: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn printed(run: &Run) -> String {
    format!("{}\n{}", run.stdout, run.stderr)
}

fn without_step_echo(text: &str) -> String {
    text.lines()
        .map(|line| {
            line.split("\"step\":\"")
                .enumerate()
                .map(|(index, part)| {
                    if index == 0 {
                        part.to_owned()
                    } else {
                        part.split_once('"').map_or("", |(_, rest)| rest).to_owned()
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_hidden(what: &str, run: &Run) {
    let text = without_step_echo(&printed(run));
    for secret in SECRETS {
        assert!(!text.contains(secret), "{what} printed {secret}:\n{text}");
    }
}

#[test]
fn a_failing_batch_after_a_fill_hides_the_password_in_its_page_view() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    let run = batch(&tabref, false, "fill Password hunter2\nclick \"Nowhere\"\n");
    assert!(!run.ok, "{}", printed(&run));
    assert_hidden("do failure view", &run);
    assert!(
        run.stderr
            .contains(&format!("textbox Password = \"{HIDDEN}\" (type=password)")),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains(&format!("ok fill \"Password\" \"\" -> \"{HIDDEN}\"")),
        "{}",
        run.stderr
    );
    let json = batch(&tabref, true, "fill Password hunter2\nclick \"Nowhere\"\n");
    assert_hidden("do failure --json", &json);
    let error = &json.json()["error"];
    let done = &error["details"]["steps_done"][0]["data"];
    assert_eq!(done["observed"], HIDDEN, "{error}");
    assert_eq!(done["previous"], HIDDEN, "{error}");
}

#[test]
fn fill_and_type_receipts_hide_the_password_before_and_after() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    let filled = tabref.ok(&["fill", "Password", "hunter3"]);
    assert_hidden("fill receipt", &filled);
    assert_eq!(
        filled.stdout.lines().next().unwrap(),
        format!("filled \"Password\" \"\" -> \"{HIDDEN}\"")
    );
    let typed = tabref.ok(&["--json", "type", "Password", "xyz"]);
    assert_hidden("type --json", &typed);
    assert_eq!(typed.json()["data"]["observed"], HIDDEN);
    assert_eq!(typed.json()["data"]["typed"], HIDDEN);
    let refilled = tabref.ok(&["--json", "fill", "Password", "hunter4"]);
    assert_hidden("fill --json", &refilled);
    assert_eq!(refilled.json()["data"]["previous"], HIDDEN);
    let batch_ok = batch(&tabref, false, "type Password xyz\nfill User bob\n");
    assert!(batch_ok.ok, "{}", printed(&batch_ok));
    assert_hidden("do receipts", &batch_ok);
}

#[test]
fn page_views_readings_and_searches_hide_password_values() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    tabref.ok(&["fill", "Password", "hunter5"]);
    let snap = tabref.ok(&["snap"]);
    assert_hidden("snap", &snap);
    assert!(
        snap.stdout
            .contains(&format!("textbox Old = \"{HIDDEN}\" (type=password)")),
        "{}",
        snap.stdout
    );
    assert!(
        snap.stdout.contains("textbox User = \"alice\""),
        "{}",
        snap.stdout
    );
    assert_hidden("snap --json", &tabref.ok(&["--json", "snap"]));
    assert_hidden("read", &tabref.ok(&["read"]));
    let found = tabref.ok(&["find", "attrsecret9"]);
    assert!(
        found.stdout.starts_with("0 matches for \"attrsecret9\""),
        "{}",
        found.stdout
    );
    assert_eq!(printed(&found).matches("attrsecret9").count(), 1);
    let field = snap.ref_for("textbox Password");
    let read = tabref.ok(&["--json", "read", &field]);
    assert_hidden("read ref --json", &read);
    assert_eq!(read.json()["data"]["value"], HIDDEN);
    let step = batch(&tabref, false, "read Password\n");
    assert_hidden("do read", &step);
    assert!(
        step.stdout.contains(&format!("= \"{HIDDEN}\"")),
        "{}",
        step.stdout
    );
}

#[test]
fn a_value_wait_and_a_revealed_field_hide_the_password() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    tabref.ok(&["fill", "Password", "hunter6"]);
    let waited = tabref.run(&[
        "--json",
        "wait",
        "--ref",
        "Password",
        "--state",
        "value=nope",
        "--timeout",
        "1500",
    ]);
    assert!(!waited.ok, "{}", printed(&waited));
    assert_hidden("wait --json", &waited);
    assert_eq!(
        waited.json()["error"]["details"]["now"],
        format!("value \"{HIDDEN}\"")
    );
    let revealed = tabref.ok(&["click", "More"]);
    assert_hidden("change report", &revealed);
    assert!(
        revealed
            .stdout
            .contains(&format!("textfield \"PIN\" value=\"{HIDDEN}\"")),
        "{}",
        revealed.stdout
    );
    let failed = batch(&tabref, false, "click \"Nowhere\"\n");
    assert_hidden("do failure after reveal", &failed);
}
