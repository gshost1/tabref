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
