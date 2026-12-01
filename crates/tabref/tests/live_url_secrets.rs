//! Live runs proving no output prints a secret query value: an untitled
//! page at `?token=…`, whose title Chrome makes from its address, through
//! open, snap, a navigating click, tabs, find, wait and `do`, as text and
//! as `--json`. A link's own target is page content and is still shown;
//! the address the click reaches is not. Opt-in:
//! `TABREF_LIVE=1 cargo test -p tabref --test live_url_secrets`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::Write;
use std::process::{Command, Stdio};

use common::{Harness, Run, harness, live, serve};

const SECRET: &str = "s3cr3t";

const LINKED: &[&str] = &["c0de-next", "fr4g-tok"];

const UNTITLED: &str = r#"<!doctype html><p>Signed link</p>
<a href="/leak?code=c0de-next&x=2#access_token=fr4g-tok">Next</a>
<button onclick="history.pushState({}, '', location.pathname + '?session=' + 's3cr' + '3t-push&x=3')">Stay</button>"#;

fn site() -> (Harness, String) {
    let port = serve(&[("/leak", UNTITLED)]);
    let tabref = harness("url-secrets");
    let url = format!("http://127.0.0.1:{port}/leak?token={SECRET}&x=1");
    (tabref, url)
}

fn printed(run: &Run) -> String {
    format!("{}\n{}", run.stdout, run.stderr)
}

fn assert_redacted(what: &str, run: &Run) {
    let text = printed(run);
    assert!(!text.contains(SECRET), "{what} printed {SECRET}:\n{text}");
}

fn assert_address_redacted(what: &str, text: &str) {
    for value in LINKED {
        assert!(!text.contains(value), "{what} printed {value}:\n{text}");
    }
}

fn page_lines(run: &Run) -> String {
    run.stdout
        .lines()
        .filter(|line| line.starts_with("page ") || line.contains(" -> /leak"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn addresses(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .map(|(key, value)| match key.as_str() {
                "url" | "title" | "text" | "step" | "detail" => value.to_string(),
                "lines" | "matches" => String::new(),
                _ => addresses(value),
            })
            .collect(),
        serde_json::Value::Array(items) => items.iter().map(addresses).collect(),
        _ => String::new(),
    }
}

fn batch(tabref: &Harness, json: bool, steps: &str) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tabref"));
    command.args(["--cdp", &tabref.browser.port.to_string()]);
    command.args(["--timeout", "30000"]);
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

#[test]
fn an_untitled_page_at_a_token_address_never_prints_the_token() {
    if !live() {
        return;
    }
    let (tabref, url) = site();
    let open = tabref.ok(&["open", &url]);
    assert_redacted("open", &open);
    assert!(
        open.stdout.contains("/leak?token=REDACTED&x=1"),
        "{}",
        open.stdout
    );

    let snap = tabref.ok(&["snap"]);
    assert_redacted("snap", &snap);
    assert!(snap.stdout.starts_with("page "), "{}", snap.stdout);
    assert!(snap.stdout.contains("token=REDACTED"), "{}", snap.stdout);

    let snap_json = tabref.ok(&["--json", "snap"]);
    assert_redacted("snap --json", &snap_json);
    let data = snap_json.json();
    let shown = data.to_string();
    assert!(shown.contains("token=REDACTED&x=1"), "{shown}");

    let tabs = tabref.ok(&["tabs"]);
    assert_redacted("tabs", &tabs);
    assert!(tabs.stdout.contains("token=REDACTED"), "{}", tabs.stdout);
    let tabs_json = tabref.ok(&["--json", "tabs"]);
    assert_redacted("tabs --json", &tabs_json);

    let find = tabref.ok(&["find", "nowhere-on-this-page"]);
    assert_redacted("find", &find);

    let next = snap.ref_for("Next");
    let click = tabref.ok(&["click", &next]);
    assert_redacted("click", &click);
    assert!(
        click.stdout.contains("/leak?code=REDACTED&x=2"),
        "{}",
        click.stdout
    );
    assert_address_redacted("click", &page_lines(&click));

    let stay = tabref.ok(&["snap"]).ref_for("Stay");
    let pushed = tabref.ok(&["click", &stay]);
    assert_redacted("same-document click", &pushed);
    assert!(
        pushed.stdout.contains("-> /leak?session=REDACTED&x=3"),
        "{}",
        pushed.stdout
    );
    let stay = tabref.ok(&["snap"]).ref_for("Stay");
    let pushed_json = tabref.ok(&["--json", "click", &stay]);
    assert_redacted("same-document click --json", &pushed_json);

    let wait = tabref.ok(&["wait", "--url", "session="]);
    assert_redacted("wait --url", &wait);
    assert!(wait.stdout.contains("session=REDACTED"), "{}", wait.stdout);
    assert_address_redacted("wait --url", &printed(&wait));

    let reopen = tabref.ok(&["--json", "open", &url]);
    assert_redacted("open --json", &reopen);
    let back = tabref.ok(&["snap"]).ref_for("Next");
    let click_json = tabref.ok(&["--json", "click", &back]);
    assert_redacted("click --json", &click_json);
    let fields = addresses(&click_json.json());
    assert!(fields.contains("code=REDACTED"), "{fields}");
    assert_address_redacted("click --json", &fields);

    let tabs_after = tabref.ok(&["tabs"]);
    assert_redacted("tabs after the click", &tabs_after);
    assert_address_redacted("tabs after the click", &printed(&tabs_after));
    let tabs_after_json = tabref.ok(&["--json", "tabs"]);
    assert_address_redacted("tabs --json after the click", &printed(&tabs_after_json));
}

#[test]
fn a_batch_open_and_click_never_print_the_token() {
    if !live() {
        return;
    }
    let (tabref, url) = site();
    let steps = format!("open {url}\nclick Next\nexpect url code=\n");
    let run = batch(&tabref, false, &steps);
    assert!(run.ok, "{}", printed(&run));
    assert_redacted("do", &run);
    assert!(run.stdout.contains("REDACTED"), "{}", run.stdout);
    assert_address_redacted("do", &page_lines(&run));
    let json = batch(&tabref, true, &steps);
    assert!(json.ok, "{}", printed(&json));
    assert_redacted("do --json", &json);
    assert_address_redacted("do --json", &addresses(&json.json()));
}
