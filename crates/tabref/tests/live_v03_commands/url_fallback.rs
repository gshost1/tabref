use super::{harness, live, serve};

pub(super) fn url_fallback_titles_are_redacted_in_view_and_tab_replies() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<p>Root page</p>"),
        ("/e.html", "<p>Untitled page</p>"),
    ]);
    let harness = harness("v03-url-title");
    let run = |args: &[&str]| {
        harness
            .ok(&[&["--format", "0.3", "--json"][..], args].concat())
            .json()
    };
    let base = format!("http://127.0.0.1:{port}");
    let root = run(&["open", &base]);
    let root_tabs = run(&["tabs"]);
    let root_tab = &root_tabs["data"]["tabs"][0];
    assert_eq!(root_tab["title"], "");
    assert_eq!(root["data"]["view"]["title"], "");
    assert_eq!(
        root["text"].as_str().unwrap().lines().next().unwrap(),
        format!("page (untitled) {base}/")
    );
    let root_id = root_tab["id"].as_str().unwrap();
    assert_eq!(
        root_tabs["text"].as_str().unwrap().lines().next().unwrap(),
        format!("*[0] (untitled) {base}/ id={}", &root_id[..8])
    );
    let url = format!("{base}/e.html?token=REDACTED&x=a%2Fb");
    let opened = run(&[
        "open",
        "--new-tab",
        &format!("{base}/e.html?token=se%20cret%E2%9C%93&x=a%2Fb"),
    ]);
    let seen = run(&["see"]);
    let tabs = run(&["tabs"]);
    assert_eq!(opened["data"]["view"]["title"], "");
    assert_eq!(seen["data"]["view"]["title"], "");
    assert_eq!(tabs["data"]["tabs"][1]["title"], "");
    let tab_id = tabs["data"]["tabs"][1]["id"].as_str().unwrap();
    for (reply, prefix, expected) in [
        (
            &opened,
            "-> new tab 1",
            "-> new tab 1 (untitled), now the current tab".to_owned(),
        ),
        (&seen, "page ", format!("page (untitled) {url}")),
        (
            &tabs,
            "*[1]",
            format!("*[1] (untitled) {url} id={}", &tab_id[..8]),
        ),
    ] {
        for secret in ["se cret✓", "se%20cret"] {
            assert!(!reply.to_string().contains(secret), "{reply}");
        }
        let line = reply["text"]
            .as_str()
            .unwrap()
            .lines()
            .find(|line| line.starts_with(prefix))
            .unwrap();
        assert_eq!(line, expected);
        println!("{line}");
    }
}
