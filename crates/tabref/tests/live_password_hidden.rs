//! Live runs proving no output prints what a password input holds: the
//! `do` failure view, action receipts, readings, waits, searches, change
//! reports and their `--json` forms. Opt-in:
//! `TABREF_LIVE=1 cargo test -p tabref --test live_password_hidden`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{Harness, Run, harness, live, serve};

use tabref_core::contract::HIDDEN_VALUE as HIDDEN;

const LOGIN: &str = r#"<!doctype html><title>Login</title><h1>Sign in</h1>
<form onsubmit="event.preventDefault()"><label>User <input name=user value="alice"></label>
<label>Password <input type=password name=pw></label>
<label>Old <input type=password name=old value="attrsecret9"></label>
<button type=button onclick="document.getElementById('more').hidden=false; document.getElementById('pin').value='4242secret'">More</button>
<div id=more hidden><label>PIN <input type=password id=pin></label></div>
<label>Shown <input type=password autocomplete=current-password id=shown></label>
<button type=button onclick="const f=document.getElementById('shown'); f.type=f.type==='password'?'text':'password'">Show password</button>
<label>Switch <input id=switch autocomplete=off oninput="this.type='password'"></label>
<label>Card PIN <input style="-webkit-text-security:disc" value="maskedpin77"></label>
<label>Note <textarea style="-webkit-text-security:disc">maskednote88</textarea></label>
<div contenteditable role=textbox aria-label="Secret note" style="-webkit-text-security:disc">maskededit66</div>
<button>Sign in</button></form>"#;

const SECRETS: &[&str] = &[
    "hunter",
    "attrsecret9",
    "4242secret",
    "typedsecret7",
    "togglesecret3",
    "switchsecret5",
    "maskedpin77",
    "maskednote88",
    "maskededit66",
];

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

fn assert_hidden(what: &str, run: &Run) {
    let text = printed(run);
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
    let done = &error["details"]["steps_done"][0];
    assert_eq!(done["data"]["observed"], HIDDEN, "{error}");
    assert_eq!(done["data"]["previous"], HIDDEN, "{error}");
    assert_eq!(done["step"], format!("fill {HIDDEN}"), "{error}");
    let own = batch(&tabref, false, "fill \"Nowhere\" hunter9\n");
    assert!(!own.ok, "{}", printed(&own));
    assert_hidden("failing fill step", &own);
    assert!(
        own.stderr
            .contains(&format!("step 1 `fill \"Nowhere\" {HIDDEN}`")),
        "{}",
        own.stderr
    );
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
    let typed = tabref.ok(&["--json", "type", "Password", "typedsecret7"]);
    assert_hidden("type --json", &typed);
    assert_eq!(typed.json()["data"]["observed"], HIDDEN);
    assert_eq!(typed.json()["data"]["typed"], HIDDEN);
    let refilled = tabref.ok(&["--json", "fill", "Password", "hunter4"]);
    assert_hidden("fill --json", &refilled);
    assert_eq!(refilled.json()["data"]["previous"], HIDDEN);
    let batch_ok = batch(
        &tabref,
        false,
        "type Password typedsecret7\nfill User bob\n",
    );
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
fn a_revealed_password_field_is_hidden_in_the_change_report() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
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

#[test]
fn a_shown_password_and_a_field_that_turns_password_stay_hidden() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    let filled = tabref.ok(&["fill", "Shown", "togglesecret3"]);
    assert_hidden("fill before show", &filled);
    let shown = tabref.ok(&["click", "Show password"]);
    assert_hidden("show-password change report", &shown);
    let snap = tabref.ok(&["snap"]);
    assert_hidden("snap after show", &snap);
    assert!(
        snap.stdout
            .contains(&format!("textbox Shown = \"{HIDDEN}\"")),
        "{}",
        snap.stdout
    );
    assert_hidden("do read after show", &batch(&tabref, false, "read Shown\n"));
    let switched = tabref.ok(&["--json", "fill", "Switch", "switchsecret5"]);
    assert_hidden("fill that switches type", &switched);
    assert_eq!(switched.json()["data"]["observed"], HIDDEN);
    assert_hidden("snap after switch", &tabref.ok(&["snap"]));
}

#[test]
fn text_drawn_masked_is_hidden_like_a_password() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    let snap = tabref.ok(&["snap"]);
    assert_hidden("snap of masked fields", &snap);
    assert!(
        snap.stdout
            .contains(&format!("textbox Card PIN = \"{HIDDEN}\"")),
        "{}",
        snap.stdout
    );
    assert_hidden("read", &tabref.ok(&["read"]));
    assert_hidden("find", &tabref.ok(&["find", "Card PIN"]));
    let typed = batch(
        &tabref,
        true,
        "type \"Card PIN\" 1\nread \"Note\"\nfill \"Secret note\" maskededit66\n",
    );
    assert!(typed.ok, "{}", printed(&typed));
    assert_hidden("type and read masked fields", &typed);
    let steps = &typed.json()["data"]["steps"];
    assert_eq!(steps[0]["data"]["observed"], HIDDEN, "{steps}");
    assert_eq!(steps[1]["data"]["value"], HIDDEN, "{steps}");
    assert_eq!(steps[2]["data"]["observed"], HIDDEN, "{steps}");
    assert_hidden("snap after edit", &tabref.ok(&["snap"]));
    assert_hidden("find after edit", &tabref.ok(&["find", "Secret note"]));
}

#[test]
fn a_value_wait_on_a_password_field_is_refused_without_the_value() {
    if !live() {
        return;
    }
    let (tabref, _) = site();
    tabref.ok(&["fill", "Password", "hunter7"]);
    for wanted in ["value=hunter7", "value=hunter8"] {
        let waited = tabref.run(&["--json", "wait", "--ref", "Password", "--state", wanted]);
        assert!(!waited.ok, "{}", printed(&waited));
        assert_hidden("refused wait", &waited);
        let error = &waited.json()["error"];
        assert_eq!(error["details"]["kind"], "secret_value_wait", "{error}");
    }
    let expected = batch(&tabref, false, "expect \"Password\" is value=hunter7\n");
    assert!(!expected.ok, "{}", printed(&expected));
    assert_hidden("refused expect", &expected);
    assert!(
        expected.stderr.contains(&format!("is value={HIDDEN}`")),
        "{}",
        expected.stderr
    );
    let user = tabref.ok(&["wait", "--ref", "User", "--state", "value=alice"]);
    assert!(user.ok, "{}", printed(&user));
}
