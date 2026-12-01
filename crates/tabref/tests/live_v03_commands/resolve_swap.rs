use super::{harness, live, serve};

#[test]
fn see_resolves_controls_inside_cards() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/section",
            concat!(
                r#"<section aria-label="Card A"><h3>Card A</h3><p>Order 7001</p><button>Pay</button></section>"#,
                r#"<section aria-label="Card B"><h3>Card B</h3><p>Order 7002</p><button>Pay</button></section>"#,
            ),
        ),
        (
            "/article",
            concat!(
                "<article><h3>Card A</h3><p>Order 7001</p><button>Pay</button></article>",
                "<article><h3>Card B</h3><p>Order 7002</p><button>Pay</button></article>",
            ),
        ),
    ]);
    let harness = harness("v03-card-resolution");
    for path in ["section", "article"] {
        harness.ok(&[
            "--format",
            "0.3",
            "open",
            &format!("http://127.0.0.1:{port}/{path}"),
        ]);
        let text = harness
            .ok(&["--format", "0.3", "see", r#""Pay" in "Order 7002""#])
            .stdout;
        assert!(text.contains("button Pay]"), "{text}");
    }
}

#[test]
fn see_resolves_after_and_in_a_semantic_row() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        concat!(
            "<p>First paragraph</p><button>Store</button>",
            "<table role='table'><tr><td>Order 4411</td><td><button>Edit</button></td></tr></table>"
        ),
    )]);
    let harness = harness("v03-semantic-row");
    harness.ok(&[
        "--format",
        "0.3",
        "open",
        &format!("http://127.0.0.1:{port}/"),
    ]);
    for (query, token) in [
        (r#""Store" after "First paragraph""#, "button Store]"),
        (r#""Edit" in "Order 4411""#, "button Edit]"),
    ] {
        let text = harness.ok(&["--format", "0.3", "see", query]).stdout;
        assert!(text.contains(token), "{text}");
    }
}

#[test]
fn find_renders_engine_hits_in_page_order_with_refs_and_hidden_expander() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        concat!(
            "<h2>Catalog</h2><p>matchword first</p><button>matchword control</button>",
            "<details><summary>More</summary><p>matchword hidden</p></details>",
        ),
    )]);
    let harness = harness("v03-per-match-find");
    harness.ok(&[
        "--format",
        "0.3",
        "open",
        &format!("http://127.0.0.1:{port}/"),
    ]);
    let reply = harness
        .ok(&["--format", "0.3", "--json", "see", "--find", "matchword"])
        .json();
    let hits = reply["data"]["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 3);
    for (hit, line) in hits
        .iter()
        .zip(["matchword first", "matchword control", "matchword hidden"])
    {
        assert_eq!(hit["hits"], 1);
        assert_eq!(hit["line"], line);
        assert_eq!(hit["section"], serde_json::json!(["Catalog"]));
    }
    assert_eq!(hits[0]["hidden"], false);
    assert_eq!(hits[1]["hidden"], false);
    assert_eq!(hits[2]["hidden"], true);
    let reference = hits[1]["control"]["ref"].as_str().unwrap();
    let expander = hits[2]["expander"]["ref"].as_str().unwrap();
    assert!(hits[1]["control"].get("id").is_none());
    assert!(hits[2]["expander"].get("id").is_none());
    assert_eq!(
        reply["text"],
        format!(
            concat!(
                "3 matches for \"matchword\" (1 hidden)\n",
                "- Catalog | matchword first\n",
                "- Catalog | [{reference} button matchword control]\n",
                "- Catalog | matchword hidden (hidden; expand [{expander} disclosure More (collapsed)])"
            ),
            reference = reference,
            expander = expander
        )
    );
}

#[test]
fn url_fallback_titles_are_redacted_in_view_and_tab_replies() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<title>Start</title>"),
        ("/untitled", "<p>Untitled page</p>"),
    ]);
    let harness = harness("v03-url-title");
    let run = |args: &[&str]| {
        harness
            .ok(&[&["--format", "0.3", "--json"][..], args].concat())
            .json()
    };
    let base = format!("http://127.0.0.1:{port}");
    run(&["open", &base]);
    let url = format!("{base}/untitled?token=secret123");
    let opened = run(&["open", "--new-tab", &url]);
    let seen = run(&["see"]);
    let tabs = run(&["tabs"]);
    for (reply, prefix) in [(&opened, "-> new tab 1"), (&seen, "page "), (&tabs, "*[1]")] {
        assert!(!reply.to_string().contains("secret123"), "{reply}");
        let line = reply["text"]
            .as_str()
            .unwrap()
            .lines()
            .find(|line| line.starts_with(prefix))
            .unwrap();
        let title = line.split('"').nth(1).unwrap();
        assert!(title.ends_with("/untitled?token=REDACTED"), "{line}");
    }
}
