use super::{harness, live, serve};

#[test]
fn see_text_matches_the_json_envelopes_text() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<title>Stable</title><button>Save</button>")]);
    let harness = harness("v03-see-text");
    let url = format!("http://127.0.0.1:{port}/");
    harness.ok(&["--format", "0.3", "open", &url]);
    let plain = harness.ok(&["--format", "0.3", "see"]);
    let json = harness.ok(&["--format", "0.3", "--json", "see"]).json();
    assert_eq!(
        plain.stdout,
        format!("{}\n", json["text"].as_str().unwrap())
    );
    assert_eq!(json["data"]["view"]["url"], url);
    let batch = "see; js 1 + 1";
    let plain = harness.ok(&["--format", "0.3", "do", batch]);
    let json = harness
        .ok(&["--format", "0.3", "--json", "do", batch])
        .json();
    assert_eq!(
        plain.stdout,
        format!("{}\n", json["text"].as_str().unwrap())
    );
}

pub(super) fn assert_retired_ref(reply: &serde_json::Value) {
    let code = reply["error"]["code"].as_str().unwrap();
    assert!(matches!(code, "stale_ref" | "cdp_node_gone"), "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(
        reply["text"]
            .as_str()
            .unwrap()
            .starts_with(&format!("error {code}: {message}")),
        "{reply}"
    );
}

#[test]
fn directional_scroll_prefers_the_exact_block_over_a_same_named_button() {
    if !live() {
        return;
    }
    let rows = (0..75)
        .map(|i| format!("<li>Row {i}</li>"))
        .collect::<Vec<_>>()
        .join("");
    let page = format!(
        r#"<button>Rows</button><section id="rows" aria-label="Rows" style="height:120px;overflow:auto;line-height:20px">
        <ul>{rows}</ul></section>
        <script>
        const rows = document.querySelector('#rows');
        rows.addEventListener('scroll', () => {{
          if (rows.scrollTop < 1200 || rows.querySelector('#final')) return;
          rows.querySelector('ul').insertAdjacentHTML('beforeend', '<li id="final">Final marker</li>');
        }});
        </script>"#
    );
    let port = serve(&[("/", &page)]);
    let harness = harness("v03-scroll-labelled-block");
    let run = |args: &[&str]| {
        harness
            .ok(&[&["--format", "0.3"][..], args].concat())
            .stdout
    };
    let url = format!("http://127.0.0.1:{port}/");
    for args in [
        &["scroll", "down", "Rows", "--until", "Final marker"][..],
        &["do", r#"scroll down "Rows" --until 'Final marker'"#],
        &["do", r#"scroll down in "Rows""#],
    ] {
        run(&["open", &url]);
        assert_eq!(
            run(&["js", "document.querySelector('#rows').scrollTop"]).trim(),
            "0"
        );
        let reply = run(args);
        let moved = run(&["js", "document.querySelector('#rows').scrollTop"])
            .trim()
            .parse::<u32>()
            .unwrap();
        let min_pixels = if args.last().unwrap().contains("Final marker") {
            1_200
        } else {
            1
        };
        assert!(moved >= min_pixels, "{args:?}: scrolled {moved}px: {reply}");
    }
}

#[test]
fn directional_scroll_requires_a_scrollable_block_for_explicit_labels() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/pick",
            r#"<section aria-label="Pick"><p>Not scrollable</p></section>
            <div id="scrollbox" style="height:120px;overflow:auto">
            <button>Pick</button><p style="height:900px">Rows</p></div>"#,
        ),
        (
            "/files",
            r#"<section aria-label="Files">
            <section id="scrollbox" aria-label="Files" style="height:120px;overflow:auto">
            <p style="height:900px">Rows</p></section></section>"#,
        ),
        (
            "/docs",
            r#"<div id="scrollbox" style="height:120px;overflow:auto">
            <button>Docs</button><p style="height:900px">Rows</p></div>"#,
        ),
    ]);
    let harness = harness("v03-scroll-scrollable-label");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    for (path, step, message, pixels) in [
        ("/pick", r#"scroll down "Pick""#, None, 600),
        ("/files", r#"scroll down in "Files""#, None, 600),
        (
            "/docs",
            r#"scroll down in "Docs""#,
            Some(r#"no scrollable block is labelled "Docs""#),
            0,
        ),
    ] {
        assert!(run(&["open", &format!("http://127.0.0.1:{port}{path}")]).ok);
        let result = run(&["do", step]);
        assert_eq!(result.ok, message.is_none(), "{step}: {}", result.stdout);
        if let Some(message) = message {
            assert_eq!(result.json()["error"]["code"], "locate_not_found");
            assert_eq!(result.json()["error"]["message"], message);
        }
        let position = run(&["js", "document.querySelector('#scrollbox').scrollTop"]);
        assert_eq!(
            position.json()["data"]["value"],
            pixels,
            "{step}: {}",
            result.stdout
        );
    }
}

#[test]
fn see_prefers_exact_block_labels_then_heading_sections() {
    if !live() {
        return;
    }
    let billing = r#"<section aria-label="Billing"><h2>Billing</h2><p>Due soon</p><button>Pay now</button></section>"#;
    let both = format!("<button>Billing</button>{billing}");
    let port = serve(&[
        ("/billing", billing),
        (
            "/nav",
            r#"<nav aria-label="Main menu"><a href="/">Home</a></nav>"#,
        ),
        ("/both", &both),
        (
            "/heading",
            "<h2>Statement</h2><p>Balance due</p><h2>Next</h2><p>Outside section</p>",
        ),
        (
            "/ambiguous",
            r#"<section aria-label="Billing"><button>Pay</button></section><nav aria-label="Billing"><a href="/">Home</a></nav>"#,
        ),
    ]);
    let harness = harness("v03-labelled-blocks");
    let open = |path: &str| {
        harness.ok(&[
            "--format",
            "0.3",
            "open",
            &format!("http://127.0.0.1:{port}{path}"),
        ]);
    };
    let see = |args: &[&str]| {
        harness
            .ok(&[&["--format", "0.3", "see"][..], args].concat())
            .stdout
    };
    for (path, args, expected, excluded) in [
        (
            "/billing",
            &[r#""Billing""#][..],
            "button Pay now]",
            "button Billing]",
        ),
        (
            "/nav",
            &["--text", r#""Main menu""#],
            "Main menu:",
            "Billing:",
        ),
        (
            "/both",
            &[r#""Billing""#],
            "button Pay now]",
            "button Billing]",
        ),
        (
            "/both",
            &[r#"button "Billing""#],
            "button Billing]",
            "button Pay now]",
        ),
        (
            "/heading",
            &[r#""Statement""#],
            "Balance due",
            "Outside section",
        ),
    ] {
        open(path);
        let text = see(args);
        assert!(!text.contains(excluded), "{text}");
        let matched = text
            .lines()
            .find(|line| line.contains(expected))
            .unwrap_or_else(|| panic!("{text}"));
        eprintln!("{path} {args:?}: {}", matched.trim());
    }
    open("/ambiguous");
    let reply = harness.run(&["--format", "0.3", "--json", "see", r#""Billing""#]);
    assert!(!reply.ok, "{}", reply.stdout);
    let json = reply.json();
    let text = json["text"].as_str().unwrap();
    let first = text.lines().next().unwrap();
    assert_eq!(
        first,
        "error locate_ambiguous: 2 blocks are labelled \"Billing\": [region Billing], [nav Billing]"
    );
    eprintln!("/ambiguous: {first}");
}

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
