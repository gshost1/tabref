//! Opt-in CLI alias checks against the loopback fixture server and headless Chrome.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Harness, harness, live, serve};

const PAGE: &str = r#"<!doctype html><html lang="en"><head><title>Shop</title></head><body>
<main>
<h1>Checkout</h1>
<h2>Summary</h2>
<p>Total: 42 EUR</p>
<button>Save</button>
</main>
</body></html>"#;

fn same_output(tabref: &Harness, new: &[&str], old: &[&str]) {
    assert_eq!(
        tabref.ok(new).stdout,
        tabref.ok(old).stdout,
        "{new:?} vs {old:?}"
    );
}

#[test]
fn five_commands_use_the_legacy_output() {
    if !live() {
        return;
    }
    let port = serve(&[("/", PAGE)]);
    let tabref = harness("five");
    let opened = tabref.ok(&["open", &format!("http://127.0.0.1:{port}/")]);
    let save = opened.ref_for("button Save");
    let (_, short) = save.split_once(':').unwrap();

    same_output(&tabref, &["see"], &["snap"]);
    same_output(&tabref, &["see", short], &["snap", "--root", short]);
    same_output(
        &tabref,
        &["see", "--find", "Checkout"],
        &["find", "Checkout"],
    );
    same_output(&tabref, &["see", "--text"], &["read", "--main"]);
    same_output(&tabref, &["do", "click", short], &["click", short]);
    same_output(&tabref, &["tabs"], &["tabs"]);
}

#[test]
fn batch_see_reuses_the_read_steps_and_accepts_their_new_options() {
    if !live() {
        return;
    }
    let port = serve(&[("/", PAGE)]);
    let tabref = harness("five-batch");
    tabref.ok(&["open", &format!("http://127.0.0.1:{port}/")]);
    let see = "see\nsee --find Checkout\nsee --text";
    let legacy = "snap\nfind Checkout\nread";
    let actual = tabref.ok(&["do", see]).stdout;
    let expected = tabref.ok(&["do", legacy]).stdout;
    assert!(actual.starts_with("ok snap\npage \"Shop\""), "{actual}");
    let (_, actual_reads) = actual.split_once("\nok find ").unwrap();
    let (_, expected_reads) = expected.split_once("\nok find ").unwrap();
    assert_eq!(actual_reads, expected_reads);
    same_output(
        &tabref,
        &["do", r#"see --text button "Save""#],
        &["do", r#"read button "Save""#],
    );

    let save = tabref.ok(&["snap"]).ref_for("button Save");
    let advanced = format!(
        "see {save} --from 1 --to 10\nsee --find Save --role button\nsee --text --section Summary"
    );
    let output = tabref.ok(&["do", &advanced]).stdout;
    assert!(
        output.contains("ok snap") && output.contains("button Save"),
        "{output}"
    );
    assert!(
        output.contains("ok find") && output.contains("ok read"),
        "{output}"
    );
    assert!(output.contains("Total: 42 EUR"), "{output}");

    let screenshot = tabref.run(&["do", "see --png=out.png"]);
    assert!(!screenshot.ok);
    assert!(
        screenshot
            .stderr
            .contains("--png is not available in do batches"),
        "{}",
        screenshot.stderr
    );

    let invalid = tabref.run(&["do", "see button Save"]);
    assert!(!invalid.ok);
    assert!(
        invalid.stderr.contains("unexpected argument 'Save'")
            && !invalid.stderr.contains("error: unexpected")
            && !invalid.stderr.contains("Usage:"),
        "{}",
        invalid.stderr
    );
}
