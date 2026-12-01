use super::{harness, live, serve};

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
