//! Live runs proving a `do` batch never echoes a passphrase it types or a
//! value it waits for, a password field stays hidden after a toggle with
//! no `autocomplete`, an ordinary field marked `autocomplete=new-password`
//! keeps its value, a change report never tells the length of masked
//! text, a lone `•` in a name stays as the page shows it, and a password
//! field of one page leaves the fields of the next site readable. Opt-in:
//! `TABREF_LIVE=1 cargo test -p tabref --test live_password_echo`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{Harness, Run, harness, live, serve};

use tabref_core::contract::HIDDEN_VALUE as HIDDEN;

const FORM: &str = r#"<!doctype html><title>Account</title><h1>Account</h1>
<form onsubmit="event.preventDefault()">
<label>Password <input type=password name=pw></label>
<label>Toggled <input type=password id=bare></label>
<button type=button onclick="const f=document.getElementById('bare'); f.type=f.type==='password'?'text':'password'">Reveal</button>
<label>City <input autocomplete=new-password value="Paris"></label>
<div contenteditable role=textbox aria-label="Nested" style="-webkit-text-security:disc">nested22</div>
</form>"#;

const WORDS: &[&str] = &[
    "zebra",
    "quartz",
    "violin",
    "toggledsecret4",
    "nested22",
    "correct",
    "horse",
    "battery",
];

const RATE: &str = r#"<!doctype html><title>Rate</title>
<button onclick="this.textContent='Rated'">Rate • 4.5</button>
<a href="/about">Home • About</a>
<button>Code <span style="-webkit-text-security:disc">1234</span></button>"#;

const LOGIN: &str = r#"<!doctype html><title>Login</title>
<label>U1 <input type=password value=a1></label>
<label>U2 <input type=password value=b2></label>"#;

const PLAIN: &str = r#"<!doctype html><title>Plain</title>
<label>F1 <input type=text value=v1></label>
<label>F2 <input type=text value=v2></label>"#;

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

#[test]
fn a_waited_value_with_a_target_that_is_not_an_element_is_refused() {
    if !live() {
        return;
    }
    let tabref = site();
    for steps in [
        "expect Password is value=zebra quartz\n",
        "expect Password is \"value=zebra quartz\"\n",
        "wait Password is value=zebra\n",
        "expect \"Pw is value=zebra quartz\"\n",
        "wait \"Pw is value=zebra\"\n",
        "expect Pw \"is value=zebra\"\n",
    ] {
        let text = batch(&tabref, &["--timeout", "4000"], steps);
        assert!(!text.ok, "{}", printed(&text));
        assert_hidden(steps, &text);
        assert!(
            printed(&text).contains("INVALID_ARGS"),
            "{}",
            printed(&text)
        );
        let run = batch(&tabref, &["--json", "--timeout", "4000"], steps);
        assert!(!run.ok, "{}", printed(&run));
        assert_hidden(steps, &run);
        let error = &run.json()["error"];
        assert_eq!(error["code"], "INVALID_ARGS", "{error}");
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("needs an element"),
            "{error}"
        );
    }
    for flags in [&[][..], &["--json"][..]] {
        let gone = batch(&tabref, flags, "expect gone \"Pw value=zebra\"\n");
        assert!(gone.ok, "{}", printed(&gone));
        assert_hidden("gone wait", &gone);
    }
}

#[test]
fn partly_quoted_text_is_never_echoed_as_the_target() {
    if !live() {
        return;
    }
    let tabref = site();
    for flags in [&[][..], &["--json"][..]] {
        let run = batch(&tabref, flags, "fill Nope \"correct horse\" battery\n");
        assert!(!run.ok, "{}", printed(&run));
        assert_hidden("partly quoted", &run);
    }
}

#[test]
fn a_lone_bullet_in_a_name_stays_and_can_be_clicked() {
    if !live() {
        return;
    }
    let port = serve(&[("/rate", RATE)]);
    let tabref = harness("password-echo-rate");
    tabref.ok(&["open", &format!("http://127.0.0.1:{port}/rate")]);
    let snap = tabref.ok(&["snap"]);
    assert!(snap.stdout.contains("button Rate • 4.5"), "{}", snap.stdout);
    assert!(snap.stdout.contains("Home • About"), "{}", snap.stdout);
    assert!(
        snap.stdout.contains(&format!("button Code {HIDDEN}]")),
        "{}",
        snap.stdout
    );
    assert!(!snap.stdout.contains("Rate ••"), "{}", snap.stdout);
    tabref.ok(&["click", "Rate • 4.5"]);
    let after = tabref.ok(&["snap"]);
    assert!(after.stdout.contains("button Rated"), "{}", after.stdout);
}

#[test]
fn a_password_page_leaves_the_fields_of_the_next_site_readable() {
    if !live() {
        return;
    }
    let port = serve(&[("/login", LOGIN), ("/plain", PLAIN)]);
    let tabref = harness("password-echo-next-site");
    tabref.ok(&["open", &format!("http://127.0.0.1:{port}/login")]);
    let login = tabref.ok(&["snap"]);
    assert!(
        login.stdout.contains(&format!("textbox U1 = \"{HIDDEN}\"")),
        "{}",
        login.stdout
    );
    tabref.ok(&["open", &format!("http://localhost:{port}/plain")]);
    let snap = tabref.ok(&["snap"]);
    assert!(
        snap.stdout.contains("textbox F1 = \"v1\""),
        "{}",
        snap.stdout
    );
    assert!(
        snap.stdout.contains("textbox F2 = \"v2\""),
        "{}",
        snap.stdout
    );
    let filled = tabref.ok(&["fill", "F2", "hello"]);
    assert!(
        filled
            .stdout
            .starts_with("filled \"F2\" \"v2\" -> \"hello\""),
        "{}",
        filled.stdout
    );
    tabref.ok(&["wait", "--ref", "F1", "--state", "value=v1"]);
}
