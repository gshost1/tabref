#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[test]
fn v03_line_ranges_are_usage_errors() {
    for args in [
        &["see", "--from", "1"][..],
        &["see", "--text", "--to", "3"],
        &["read", "--from", "2"],
        &["read", "--to", "3"],
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_tabref"))
            .args(["--format", "0.3"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("--rows"));
    }
}

#[path = "live_v03_commands/assertions.rs"]
mod assertions;
#[cfg(target_os = "linux")]
#[path = "live_v03_commands/callers.rs"]
mod callers;
mod common;
#[path = "live_v03_commands/queries.rs"]
mod queries;
#[path = "live_v03_commands/resolve_swap.rs"]
mod resolve_swap;
#[path = "live_v03_commands/saved_order.rs"]
mod saved_order;
#[path = "live_v03_commands/url_fallback.rs"]
mod url_fallback;
#[path = "live_v03_commands/wait_ref.rs"]
mod wait_ref;

use assertions::assert_delta_or_view;
#[cfg(unix)]
use common::slow_serve::run_env;
use common::{harness, live, serve};
use resolve_swap::assert_retired_ref;

#[cfg(unix)]
const DEFINITIONS: &str = include_str!("fixtures/view/definitions.html");
#[cfg(unix)]
const OTHER: &str = include_str!("fixtures/view/hidden.html");

#[test]
fn cold_miss_for_a_previously_shown_ref_is_stale() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button id='save'>Save</button>")]);
    let harness = harness("v03-stale-ref");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    let opened = run(&["open", &format!("http://127.0.0.1:{port}/")]);
    assert!(opened.ok, "{}", opened.stderr);
    let model = opened.json();
    let (reference, _) = model["text"]
        .as_str()
        .unwrap()
        .split_once("[e")
        .unwrap()
        .1
        .split_once(" button Save]")
        .unwrap();
    let reference = format!("e{reference}");
    let removed = run(&["js", "document.getElementById('save').remove(); true"]);
    assert!(removed.ok, "{}", removed.stderr);
    let refused = run(&["do", &format!("click {reference}")]);
    assert!(!refused.ok);
    let json = refused.json();
    assert_eq!(json["version"], "0.3");
    assert_retired_ref(&json);
    assert_eq!(
        json["error"]["message"],
        format!("{reference} is gone (was [{reference} button Save])")
    );
    let see = run(&["see", &reference]).json();
    assert_retired_ref(&see);
    assert_eq!(see["error"]["message"], json["error"]["message"]);
    let unknown = run(&["do", "click e999"]).json();
    assert_eq!(unknown["error"]["message"], "e999 is gone");
    assert_delta_or_view(&unknown, &["stale_ref"]);
    for marker in ["{ref}", "{subject}", "{fresh}", "@s"] {
        assert!(!refused.stdout.contains(marker));
    }
}

#[cfg(unix)]
#[test]
fn locator_refusal_preserves_page_placeholders() {
    if !live() {
        return;
    }
    let name = "Locked {ref} {fresh} {subject}";
    let page = format!("<button disabled>{name}</button>");
    let port = serve(&[("/", &page)]);
    let harness = harness("v03-literal-markers");
    harness.ok(&[
        "--format",
        "0.3",
        "open",
        &format!("http://127.0.0.1:{port}/"),
    ]);
    let args = format!("click \"{name}\"");
    let refused = harness.run(&["--format", "0.3", "--json", "do", &args]);
    assert!(!refused.ok);
    let json = refused.json();
    assert!(json["text"].as_str().unwrap().contains(name), "{json}");
    assert!(
        json["error"]["message"].as_str().unwrap().contains(name),
        "{json}"
    );
}

#[cfg(unix)]
#[test]
fn click_that_closes_its_tab_keeps_the_receipt() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<a href='/popup' target='_blank'>Open popup</a>"),
        (
            "/popup",
            "<title>Popup</title><button onclick='window.close()'>Close me</button>",
        ),
    ]);
    let harness = harness("v03-close-receipt");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    assert!(run(&["open", &format!("http://127.0.0.1:{port}/")]).ok);
    let opened = run(&["do", "click \"Open popup\""]);
    assert!(opened.ok, "{}", opened.stdout);
    assert!(opened.stdout.contains("Close me"), "{}", opened.stdout);
    assert!(
        opened.json()["text"]
            .as_str()
            .unwrap()
            .lines()
            .any(|line| line == "-> new tab 1 \"Popup\", now the current tab"),
        "{}",
        opened.stdout
    );
    let closed = run(&["do", "click \"Close me\""]);
    assert!(closed.ok, "{}{}", closed.stdout, closed.stderr);
    let json = closed.json();
    let text = json["text"].as_str().unwrap();
    assert!(
        (text.starts_with("ok click ")
            || text.starts_with("sent click ")
                && text.contains("result unknown (cdp_target_gone): tabref see before you retry"))
            && text.contains("Close me"),
        "{text}"
    );
    assert!(text.contains("page changed: tab closed"), "{text}");
    assert!(json["data"]["view"].is_null());
    assert!(json["data"]["changes"].is_null());
}

#[cfg(unix)]
#[test]
fn popup_survives_when_its_opener_closes_itself() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/p9.html",
            "<title>P9</title><a href='/p10.html' target='_blank'>Open popup</a>",
        ),
        (
            "/p10.html",
            "<title>P10</title><button onclick=\"window.open('/p1.html');window.close()\">Swap</button>",
        ),
        ("/p1.html", "<title>P1</title><button>Destination</button>"),
    ]);
    let harness = harness("v03-popup-swap");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    assert!(run(&["open", &format!("http://127.0.0.1:{port}/p9.html")]).ok);
    assert!(run(&["do", r#"click "Open popup""#]).ok);
    let swapped = run(&["do", r#"click "Swap""#]);
    assert!(swapped.ok, "{}{}", swapped.stdout, swapped.stderr);
    let json = swapped.json();
    let text = json["text"].as_str().unwrap();
    let mut lines = text.lines();
    let receipt = lines.next().unwrap();
    assert!(
        (receipt.starts_with("ok click ") || receipt.starts_with("sent click "))
            && receipt.contains("Swap"),
        "{text}"
    );
    let effect = lines
        .find(|line| line.starts_with("page changed:"))
        .unwrap();
    assert!(
        matches!(
            effect,
            "page changed: tab closed" | "page changed: view unavailable"
        ),
        "{text}"
    );
    assert_eq!(
        lines.next(),
        Some("-> new tab 1 \"P1\", now the current tab"),
        "{text}"
    );
    assert_eq!(lines.next(), Some("first look: full view"), "{text}");
    assert!(lines.any(|line| line.contains("Destination")), "{text}");
    assert_eq!(json["data"]["view"]["title"], "P1");
    let next = run(&["see", r#""Quux""#]).json();
    if assert_delta_or_view(&next, &["locate_not_found"]) {
        assert!(
            next["text"].as_str().unwrap().contains("Destination"),
            "{next}"
        );
    }
}

#[cfg(unix)]
#[test]
fn ordered_replies_preserve_batch_receipts_notes_and_js_details() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<input aria-label='Name'><button disabled>Locked</button>",
    )]);
    let harness = harness("v03-batch");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    let opened = run(&["open", &format!("http://127.0.0.1:{port}/")]);
    assert!(
        opened
            .stdout
            .starts_with(r#"{"version":"0.3","ok":true,"command":"tabref open "#)
    );
    assert!(opened.stdout.find(r#","text":"#) < opened.stdout.find(r#","data":"#));
    let success = run(&["do", "note \"order 4411\"; fill textbox \"Name\" Carol"]);
    assert!(success.ok, "{}", success.stdout);
    let json = success.json();
    let steps = json["data"]["steps"].as_array().unwrap();
    assert!(steps[0]["text"].as_str().unwrap().starts_with("ok note"));
    assert_eq!(json["digest"], steps[1]["digest"]);
    assert!(json["digest"].as_str().unwrap().contains("; "));
    assert!(success.stdout.find(r#","text":"#) < success.stdout.find(r#","digest":"#));
    assert!(success.stdout.find(r#","digest":"#) < success.stdout.find(r#","data":"#));
    let failed = run(&[
        "do",
        "fill textbox \"Name\" Ada; click button \"Locked\"; fill textbox \"Name\" Never",
    ]);
    assert!(!failed.ok);
    let json = failed.json();
    let text = json["text"].as_str().unwrap();
    assert!(text.starts_with("ok fill"), "{text}");
    assert!(text.contains("\nerror "), "{text}");
    assert!(text.ends_with("\n1 step after it did not run"), "{text}");
    assert_eq!(json["error"]["details"]["failed_step"], 2);
    assert!(json["error"]["details"]["steps_done"][0]["view"].is_object());
    let outcome = &json["error"]["details"]["steps_done"][0]["outcome"];
    assert!(outcome.is_object() && outcome.get("legacy").is_none());
    assert_eq!(
        json["error"]["details"]["steps_done"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        json["error"]["details"]["disposition"]["delivery"],
        "delivery_uncertain"
    );
    let js = run(&["js", "throw new Error('boom')"]);
    assert!(!js.ok);
    assert!(
        js.stdout
            .starts_with(r#"{"version":"0.3","ok":false,"command":"#)
    );
    let keys =
        [r#","text":"#, r#","digest":"#, r#","error":"#].map(|key| js.stdout.find(key).unwrap());
    assert!(keys[0] < keys[1] && keys[1] < keys[2]);
    let js = js.json();
    assert_eq!(js["command"], "tabref js");
    assert!(js["text"].as_str().unwrap().contains("order 4411"));
    assert!(!js["text"].as_str().unwrap().contains("detail:"));
    assert!(
        js["error"]["details"]["detail"]
            .as_str()
            .unwrap()
            .contains("boom")
    );
}

#[cfg(unix)]
#[test]
fn see_do_open_and_tabs_in_both_connection_modes() {
    if !live() {
        return;
    }
    let port = serve(&[("/definitions", DEFINITIONS), ("/other", OTHER)]);
    let url = format!("http://127.0.0.1:{port}/definitions");
    let other = format!("http://127.0.0.1:{port}/other");
    for no_daemon in ["1", ""] {
        for engine in ["legacy", "mirror"] {
            let harness = harness("v03-commands");
            let env = [("TABREF_NO_DAEMON", no_daemon), ("TABREF_ENGINE", engine)];
            let run = |args: &[&str]| {
                run_env(&harness, &["--format", "0.3", "--json"], args, &env).json()
            };
            let opened = run(&["open", &url]);
            assert_eq!(opened["version"], "0.3");
            assert_eq!(opened["data"]["view"]["url"], url);
            let text = run(&["see", "--text"]);
            assert!(text["text"].as_str().unwrap().contains("Meaning of gleam"));
            assert!(!text["text"].as_str().unwrap().contains("Browse"));
            let seen = run_env(&harness, &["--format", "0.3", "--json"], &["see"], &env);
            assert_eq!(seen.stdout.lines().count(), 1);
            let seen = seen.json();
            assert!(seen.is_object());
            assert_eq!(seen["version"], "0.3");
            assert_eq!(seen["data"]["view"]["tab"], opened["data"]["view"]["tab"]);
            assert_eq!(run(&["js", "1 + 1"])["data"]["value"], 2);
            let hits = run(&["see", "--find", "lighthouse"]);
            assert!(!hits["data"]["hits"].as_array().unwrap().is_empty());
            let waited = run(&["do", "wait --text \"Meaning of gleam\""]);
            assert!(
                waited["text"]
                    .as_str()
                    .unwrap()
                    .starts_with("ok wait --text \"Meaning of gleam\"")
            );
            let action = run(&["do", "click button \"Save\" nth 1"]);
            assert!(action["digest"].as_str().unwrap().starts_with("ok click"));
            let new = run(&["open", "--new-tab", &other]);
            let tab = new["data"]["view"]["tab"].as_str().unwrap();
            assert_ne!(serde_json::Value::from(tab), opened["data"]["view"]["tab"]);
            let listed = run(&["tabs"]);
            let default = run_env(&harness, &["--json"], &["tabs"], &env);
            let legacy = run_env(&harness, &["--format", "0.2", "--json"], &["tabs"], &env);
            assert_eq!(legacy.stdout, default.stdout);
            assert!(
                listed["data"]["tabs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["id"] == tab && item["current"] == true)
            );
            let original = opened["data"]["view"]["tab"].as_str().unwrap();
            assert_eq!(run(&["tabs", original])["data"]["view"]["tab"], original);
            assert_eq!(run(&["tabs", tab])["data"]["view"]["tab"], tab);
            let closed = run(&["tabs", "--close", tab, "--list"]);
            assert_eq!(closed["data"]["closed"], tab);
            let tabs = closed["data"]["tabs"].as_array().unwrap();
            let expected = listed["data"]["tabs"].as_array().unwrap().len() - 1;
            assert_eq!(closed["data"]["tabs_left"], expected);
            assert_eq!(tabs.len(), expected);
            assert!(tabs.iter().all(|item| item["id"] != tab));
            assert_ne!(closed["data"]["current"], tab);
        }
    }
}

#[cfg(unix)]
#[test]
fn daemon_keeps_notes_and_first_look_per_caller() {
    if !live() {
        return;
    }
    let port = serve(&[("/definitions", DEFINITIONS)]);
    let url = format!("http://127.0.0.1:{port}/definitions");
    let harness = harness("v03-callers");
    let run = |caller: &str, args: &[&str]| {
        run_env(
            &harness,
            &["--format", "0.3", "--json"],
            args,
            &[("TABREF_CALLER", caller), ("TABREF_ENGINE", "mirror")],
        )
        .json()
    };
    run("A", &["open", &url]);
    let status = run_env(&harness, &["--json"], &["daemon", "status"], &[]);
    assert!(status.json()["data"]["pid"].is_u64());
    run("A", &["do", "note \"only A\""]);
    let b = run("B", &["do", "click button \"Save\" nth 1"]);
    assert!(
        b["text"]
            .as_str()
            .unwrap()
            .contains("first look: full view")
    );
    assert!(!b["text"].as_str().unwrap().contains("only A"));
    assert!(
        run("A", &["see"])["text"]
            .as_str()
            .unwrap()
            .contains("only A")
    );
}
