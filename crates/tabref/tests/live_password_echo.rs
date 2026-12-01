//! Live runs proving a `do` batch never echoes a passphrase it types or a
//! value it waits for, a password field stays hidden after a toggle with
//! no `autocomplete`, an ordinary field marked `autocomplete=new-password`
//! keeps its value, and a change report never tells the length of masked
//! text. Opt-in:
//! `TABREF_LIVE=1 cargo test -p tabref --test live_password_echo`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{Harness, Run, harness, live, serve};

const HIDDEN: &str = "••••••••";

const FORM: &str = r#"<!doctype html><title>Account</title><h1>Account</h1>
<form onsubmit="event.preventDefault()">
<label>Password <input type=password name=pw></label>
<label>Toggled <input type=password id=bare></label>
<button type=button onclick="const f=document.getElementById('bare'); f.type=f.type==='password'?'text':'password'">Reveal</button>
<label>City <input autocomplete=new-password value="Paris"></label>
<div contenteditable role=textbox aria-label="Nested" style="-webkit-text-security:disc">nested22</div>
</form>"#;

const WORDS: &[&str] = &["zebra", "quartz", "violin", "toggledsecret4", "nested22"];

fn site() -> Harness {
    let port = serve(&[("/account", FORM)]);
    let tabref = harness("password-echo");
    tabref.ok(&["open", &format!("http://127.0.0.1:{port}/account")]);
    tabref
}

fn batch(tabref: &Harness, flags: &[&str], steps: &str) -> Run {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tabref"))
        .args(["--cdp", &tabref.browser.port.to_string()])
        .args(flags)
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
    for word in WORDS {
        assert!(!text.contains(word), "{what} printed {word}:\n{text}");
    }
    let mut run_length = 0;
    for c in text.chars().chain(std::iter::once(' ')) {
        if c == '•' {
            run_length += 1;
            continue;
        }
        assert!(
            run_length == 0 || run_length == 8,
            "{what} printed a run of {run_length} bullets:\n{text}"
        );
        run_length = 0;
    }
}

#[test]
fn a_passphrase_with_spaces_is_never_echoed() {
    if !live() {
        return;
    }
    let tabref = site();
    for flags in [&[][..], &["--json"][..]] {
        let bare = batch(&tabref, flags, "fill Password zebra quartz violin\n");
        assert!(!bare.ok, "{}", printed(&bare));
        assert_hidden("bare target", &bare);
        assert!(
            printed(&bare).contains(&format!("fill {HIDDEN}")),
            "{}",
            printed(&bare)
        );
        let typed = batch(&tabref, flags, "type Password zebra quartz\n");
        assert!(!typed.ok, "{}", printed(&typed));
        assert_hidden("bare type target", &typed);
    }
    let quoted = batch(
        &tabref,
        &["--json"],
        "fill \"Password\" zebra quartz violin\nclick \"Nowhere\"\n",
    );
    assert!(!quoted.ok, "{}", printed(&quoted));
    assert_hidden("quoted target", &quoted);
    let error = &quoted.json()["error"];
    assert_eq!(
        error["details"]["steps_done"][0]["step"],
        format!("fill \"Password\" {HIDDEN}"),
        "{error}"
    );
}

#[test]
fn a_waited_value_is_never_echoed_even_when_the_target_is_missing() {
    if !live() {
        return;
    }
    let tabref = site();
    let missing = batch(
        &tabref,
        &["--json", "--timeout", "4000"],
        "expect \"Nowhere\" is \"value=zebra quartz\"\n",
    );
    assert!(!missing.ok, "{}", printed(&missing));
    assert_hidden("missing target", &missing);
    let unquoted = batch(&tabref, &[], "expect \"City\" is value=zebra quartz\n");
    assert!(!unquoted.ok, "{}", printed(&unquoted));
    assert_hidden("unquoted value", &unquoted);
    let city = batch(&tabref, &[], "expect \"City\" is value=Paris\n");
    assert!(city.ok, "{}", printed(&city));
    assert!(
        city.stdout
            .contains(&format!("ok expect \"City\" is value={HIDDEN}")),
        "{}",
        city.stdout
    );
}

#[test]
fn a_new_password_autocomplete_alone_leaves_a_field_readable() {
    if !live() {
        return;
    }
    let tabref = site();
    let snap = tabref.ok(&["snap"]);
    assert!(
        snap.stdout.contains("textbox City = \"Paris\""),
        "{}",
        snap.stdout
    );
    tabref.ok(&["wait", "--ref", "City", "--state", "value=Paris"]);
    let filled = tabref.ok(&["fill", "City", "Lyon"]);
    assert!(
        filled
            .stdout
            .starts_with("filled \"City\" \"Paris\" -> \"Lyon\""),
        "{}",
        filled.stdout
    );
}

#[test]
fn a_toggled_password_field_without_autocomplete_stays_hidden() {
    if !live() {
        return;
    }
    let tabref = site();
    assert_hidden("fill", &tabref.ok(&["fill", "Toggled", "toggledsecret4"]));
    let revealed = tabref.ok(&["click", "Reveal"]);
    assert_hidden("reveal", &revealed);
    let snap = tabref.ok(&["snap"]);
    assert_hidden("snap after reveal", &snap);
    assert!(
        snap.stdout
            .contains(&format!("textbox Toggled = \"{HIDDEN}\"")),
        "{}",
        snap.stdout
    );
    assert_hidden("read after reveal", &batch(&tabref, &[], "read Toggled\n"));
    let waited = tabref.run(&[
        "--json",
        "wait",
        "--ref",
        "Toggled",
        "--state",
        "value=toggledsecret4",
    ]);
    assert!(!waited.ok, "{}", printed(&waited));
    assert_hidden("wait after reveal", &waited);
    assert_eq!(
        waited.json()["error"]["details"]["kind"],
        "secret_value_wait"
    );
}

#[test]
fn a_change_report_never_tells_the_length_of_masked_text() {
    if !live() {
        return;
    }
    let tabref = site();
    for text in ["ab", "abcdefghijklmnopqrstuvwxyz"] {
        let filled = tabref.ok(&["--json", "fill", "Nested", text]);
        assert_hidden("masked fill", &filled);
        let snap = tabref.ok(&["snap"]);
        assert_hidden("masked snap", &snap);
    }
}
