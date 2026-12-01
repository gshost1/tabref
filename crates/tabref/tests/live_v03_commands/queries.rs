use super::{harness, live, serve};

#[test]
fn engine_locator_refusals_render_a11_tokens_and_keep_all_candidates() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        concat!(
            "<button>Save draft</button>",
            "<button>Edit</button><button>Edit</button><button>Edit</button>",
            "<button>Edit</button><button>Edit</button>",
            "<select aria-label='Size'><option>Small</option><option>Medium regular</option>",
            "<option>Medium tall</option></select>",
            "<section aria-label='Files' style='height:60px;overflow:auto'><p style='height:300px'>First</p></section>",
            "<section aria-label='Files' style='height:60px;overflow:auto'><p style='height:300px'>Second</p></section>",
        ),
    )]);
    let harness = harness("v03-a11-engine");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    let opened = run(&["open", &format!("http://127.0.0.1:{port}/")]);
    assert!(opened.ok, "{}{}", opened.stdout, opened.stderr);
    let fail = |step: &str| {
        let output = run(&["do", step]);
        assert!(!output.ok, "{step}: {}", output.stdout);
        output.json()
    };
    let missing = fail(r#"click button "Sav draft""#);
    assert_eq!(missing["error"]["code"], "locate_not_found", "{missing}");
    let line = missing["error"]["message"].as_str().unwrap();
    assert!(
        line.starts_with(r#"no control matches button "Sav draft"; closest: [e"#)
            && line.contains("button Save draft]"),
        "{line}"
    );

    let ambiguous = fail(r#"click "Edit""#);
    assert_eq!(
        ambiguous["error"]["code"], "locate_ambiguous",
        "{ambiguous}"
    );
    let line = ambiguous["error"]["message"].as_str().unwrap();
    assert!(line.starts_with(r#"5 controls match "Edit": [e"#), "{line}");
    assert_eq!(line.matches("button Edit]").count(), 3, "{line}");
    assert!(line.ends_with(", … 2 more"), "{line}");
    assert_eq!(
        ambiguous["error"]["details"]["candidates"]
            .as_array()
            .unwrap()
            .len(),
        5
    );

    for (step, code, expected) in [
        (
            r#"click "Edit" nth 6"#,
            "locate_nth_out_of_range",
            r#""Edit" nth 6 asks past the 5 matches"#,
        ),
        (
            r#"click "Edit" in "Unknown area""#,
            "locate_scope_not_found",
            r#"no text "Unknown area" to look near"#,
        ),
        (
            r#"scroll down in "Missing files""#,
            "locate_not_found",
            r#"no scrollable block is labelled "Missing files""#,
        ),
        (
            r#"scroll down in "Files""#,
            "locate_ambiguous",
            r#"2 blocks are labelled "Files": [region Files], [region Files]"#,
        ),
    ] {
        let reply = fail(step);
        assert_eq!(reply["error"]["code"], code, "{step}: {reply}");
        assert_eq!(reply["error"]["message"], expected, "{step}: {reply}");
        if step.starts_with("scroll") {
            assert_eq!(reply["error"]["details"]["kind"], "block");
        }
    }
    let unavailable = fail(r#"select "Size" Large"#);
    assert_eq!(
        unavailable["error"]["code"], "option_unavailable",
        "{unavailable}"
    );
    assert!(
        unavailable["error"]["message"]
            .as_str()
            .unwrap()
            .ends_with(r#"has no option "Large"; options: Small | Medium regular | Medium tall"#),
        "{unavailable}"
    );
    let ambiguous_option = fail(r#"select "Size" Medium"#);
    assert_eq!(
        ambiguous_option["error"]["code"], "option_ambiguous",
        "{ambiguous_option}"
    );
    assert!(
        ambiguous_option["error"]["message"]
            .as_str()
            .unwrap()
            .ends_with(r#"match "Medium": Medium regular, Medium tall"#),
        "{ambiguous_option}"
    );
}

#[test]
fn view_resolves_locators_and_heading_sections() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<h2>Plain heading</h2><p>First paragraph</p><button>Store</button><h3>Child heading</h3><p>Child paragraph</p><h2>Next heading</h2><p>Excluded paragraph</p>",
    )]);
    let harness = harness("v03-view-target");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    assert!(run(&["open", &format!("http://127.0.0.1:{port}/")]).ok);
    for args in [
        &["see", "\"Store\""][..],
        &["see", "--text", "button \"Store\""],
    ] {
        let shown = run(args);
        assert!(shown.ok, "{}{}", shown.stdout, shown.stderr);
        assert!(
            shown.json()["text"]
                .as_str()
                .unwrap()
                .contains("button Store")
        );
    }
    let shown = run(&["see", "--text", "--section", "Plain heading"]).json();
    let text = shown["text"].as_str().unwrap();
    for expected in ["Plain heading", "First paragraph", "Child paragraph"] {
        assert!(text.contains(expected), "{text}");
    }
    assert!(!text.contains("Excluded paragraph"), "{text}");
}

#[test]
fn ref_errors_show_the_current_view_and_press_keeps_its_key() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button>Save</button>")]);
    let harness = harness("v03-ref-errors");
    let run = |args: &[&str]| harness.run(&[&["--format", "0.3", "--json"][..], args].concat());
    let url = format!("http://127.0.0.1:{port}/");
    assert!(run(&["open", &url]).ok);
    let opened = run(&["open", "--new-tab", &url]).json();
    let reference = format!(
        "e{}",
        opened["text"]
            .as_str()
            .unwrap()
            .split_once("[e")
            .unwrap()
            .1
            .split_once(' ')
            .unwrap()
            .0
    );
    let press = run(&["press", "Enter", &reference]);
    assert!(press.ok, "{}{}", press.stdout, press.stderr);
    assert!(run(&["tabs", "0"]).ok);
    let refused = run(&["press", "Enter", &reference]).json();
    assert_eq!(refused["command"], press.json()["command"]);
    assert_eq!(
        refused["command"],
        format!("tabref do press Enter {reference}")
    );
    assert_eq!(
        refused["error"]["message"],
        format!("{reference} belongs to tab 1, not the current tab")
    );
    assert_eq!(refused["error"]["hint"], "tabref tabs 1");
    assert!(refused["text"].as_str().unwrap().contains("full view"));
    for reference in ["e01", "e1x"] {
        let malformed = run(&["do", &format!("click {reference}")]).json();
        assert_eq!(malformed["error"]["code"], "ref_malformed");
        assert_eq!(
            malformed["error"]["message"],
            format!("{reference:?} is not a ref; refs look like e12")
        );
        assert!(malformed["text"].as_str().unwrap().contains("full view"));
    }
}

#[test]
fn wait_timeout_uses_configured_seconds_and_shows_wait_start_update() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<p>Before</p>")]);
    let harness = harness("v03-wait-timeout");
    assert!(
        harness
            .run(&[
                "--format",
                "0.3",
                "open",
                &format!("http://127.0.0.1:{port}/")
            ])
            .ok
    );
    for args in [
        &["wait", "--text", "Nope"][..],
        &["do", "--step-timeout", "1000", "wait --text Nope"],
    ] {
        let reply = harness
            .run(
                &[
                    &["--format", "0.3", "--json", "--timeout", "2000"][..],
                    args,
                ]
                .concat(),
            )
            .json();
        let secs = if args[0] == "wait" { 2 } else { 1 };
        assert_eq!(reply["error"]["code"], "wait_timeout", "{reply}");
        assert_eq!(
            reply["error"]["message"],
            format!("\"Nope\" did not appear in {secs}s")
        );
        assert!(
            reply["text"].as_str().unwrap().contains("full view"),
            "{reply}"
        );
    }
}
