#![cfg(unix)]

use super::{harness, live, serve};

#[test]
fn new_tab_opens_append_in_saved_order() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/p7", "<title>P7</title>"),
        ("/p1", "<title>P1</title>"),
        ("/p4", "<title>P4</title>"),
        ("/p6", "<title>P6</title>"),
    ]);
    let harness = harness("v03-saved-tab-order");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    let url = |page| format!("http://127.0.0.1:{port}/{page}");
    assert!(run(&["open", &url("p7")]).ok);
    for (index, page) in ["p1", "p4", "p6"].into_iter().enumerate() {
        let opened = run(&["open", "--new-tab", &url(page)]);
        assert!(opened.ok, "{}{}", opened.stdout, opened.stderr);
        let json = opened.json();
        assert_eq!(
            json["text"].as_str().unwrap().lines().next(),
            Some(
                format!(
                    "-> new tab {} \"{}\", now the current tab",
                    index + 1,
                    page.to_uppercase()
                )
                .as_str()
            )
        );
    }
    let tabs = run(&["tabs"]).json();
    let titles: Vec<_> = tabs["data"]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tab| tab["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["P7", "P1", "P4", "P6"]);
}

#[test]
fn batch_js_popups_append_in_saved_order() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<title>Start</title>"),
        ("/first", "<title>First</title>"),
        ("/second", "<title>Second</title>"),
    ]);
    let harness = harness("v03-batch-js-tab-order");
    let run = |args: &[&str]| {
        harness
            .ok(&[&["--format", "0.3", "--json"][..], args].concat())
            .json()
    };
    run(&["open", &format!("http://127.0.0.1:{port}/")]);
    run(&[
        "do",
        "js Boolean(window.open('/first'))\njs Boolean(window.open('/second'))",
    ]);
    let tabs = run(&["tabs"]);
    let tabs = tabs["data"]["tabs"].as_array().unwrap();
    assert_eq!(tabs.len(), 3, "{tabs:?}");
    for (tab, path) in tabs.iter().zip(["/", "/first", "/second"]) {
        assert_eq!(tab["url"], format!("http://127.0.0.1:{port}{path}"));
    }
}
