#![allow(clippy::unwrap_used, clippy::panic)]

use clap::{Parser, error::ErrorKind};

use super::Cli;
use super::five::STEP_VERBS;

fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once("tabref").chain(args.iter().copied()))
}

#[test]
fn five_forms_desugar_to_the_legacy_commands() {
    let cases: &[(&[&str], &[&str])] = &[
        (
            &["open", "https://example.test"],
            &["open", "https://example.test"],
        ),
        (
            &["open", "https://example.test", "--new-tab"],
            &["open", "https://example.test", "--new-tab"],
        ),
        (&["js", "document.title"], &["js", "document.title"]),
        (&["see"], &["snap"]),
        (&["see", "-a"], &["snap", "-a"]),
        (
            &["see", "--all", "--rows", "2-5"],
            &["snap", "--all", "--rows", "2-5"],
        ),
        (
            &["see", "--full", "--from", "2", "--to", "6"],
            &["snap", "--full", "--from", "2", "--to", "6"],
        ),
        (&["see", "e12"], &["snap", "--root", "e12"]),
        (
            &["see", "e12", "--rows", "1"],
            &["snap", "--root", "e12", "--rows", "1"],
        ),
        (
            &["see", "--find", "order", "total"],
            &["find", "order", "total"],
        ),
        (
            &["see", "--find", "order total", "--role", "heading"],
            &["find", "order total", "--role", "heading"],
        ),
        (&["see", "--text"], &["read", "--main"]),
        (&["see", "--text", "e5"], &["read", "e5"]),
        (&["see", "e5", "--text"], &["read", "e5"]),
        (
            &["see", "--text", "--section", "Order total"],
            &["read", "--section", "Order total"],
        ),
        (
            &["see", "--text", "--rows", "3-4", "--from", "1", "--to", "8"],
            &[
                "read", "--main", "--rows", "3-4", "--from", "1", "--to", "8",
            ],
        ),
        (&["see", "--png"], &["screenshot"]),
        (
            &["see", "--png=order total.png"],
            &["screenshot", "--out", "order total.png"],
        ),
        (&["see", "--png", "e5"], &["screenshot", "e5"]),
        (
            &["see", "--png=order.png", "e5"],
            &["screenshot", "e5", "--out", "order.png"],
        ),
        (&["do", "click", "e5"], &["click", "e5"]),
        (
            &["do", "click", "button", "Save"],
            &["click", "button", "Save"],
        ),
        (
            &[
                "do",
                "click",
                "button",
                "Save draft",
                "in",
                "Billing details",
                "nth",
                "2",
            ],
            &[
                "click",
                "button",
                "Save draft",
                "in",
                "Billing details",
                "nth",
                "2",
            ],
        ),
        (&["do", "double-click", "e5"], &["double-click", "e5"]),
        (&["do", "fill", "e3", "a b"], &["fill", "e3", "a b"]),
        (
            &["do", "fill", "textbox", "Full name", "Ada \"A\" Smith"],
            &["fill", "textbox", "Full name", "Ada \"A\" Smith"],
        ),
        (&["do", "type", "e3", "a b"], &["type", "e3", "a b"]),
        (&["do", "select", "e3", "a b"], &["select", "e3", "a b"]),
        (&["do", "check", "e5"], &["check", "e5"]),
        (&["do", "uncheck", "e5"], &["uncheck", "e5"]),
        (&["do", "press", "Enter", "e3"], &["press", "Enter", "e3"]),
        (&["do", "focus", "e5"], &["focus", "e5"]),
        (&["do", "hover", "e5"], &["hover", "e5"]),
        (
            &["do", "scroll", "down", "--to-end"],
            &["scroll", "down", "--to-end"],
        ),
        (
            &["do", "scroll", "down", "in", "List", "--px", "50"],
            &["scroll", "down", "in", "List", "--px", "50"],
        ),
        (
            &["do", "upload", "e4", "a.txt", "b.txt"],
            &["upload", "e4", "a.txt", "b.txt"],
        ),
        (
            &["do", "wait", "--text", "Saved now"],
            &["wait", "--text", "Saved now"],
        ),
        (&["do", "wait", "--idle"], &["wait", "--idle"]),
        (&["do", "scroll", "--json"], &["scroll", "--json"]),
        (
            &[
                "--tab",
                "2",
                "--json",
                "--timeout",
                "700",
                "--dialog",
                "accept=do",
                "--cdp",
                "9222",
                "do",
                "click",
                "e5",
            ],
            &[
                "--tab",
                "2",
                "--json",
                "--timeout",
                "700",
                "--dialog",
                "accept=do",
                "--cdp",
                "9222",
                "click",
                "e5",
            ],
        ),
        (
            &["--tab", "do", "do", "click", "e5"],
            &["--tab", "do", "click", "e5"],
        ),
        (&["do", "wait", "--text", "do"], &["wait", "--text", "do"]),
        (&["do"], &["do"]),
        (&["do", "-"], &["do", "-"]),
        (&["do", "click"], &["do", "click"]),
        (&["do", "click e5\nsee"], &["do", "click e5\nsee"]),
        (
            &["do", "snap", "--step-timeout", "350"],
            &["do", "--step-timeout", "350", "snap"],
        ),
        (&["tabs"], &["tabs"]),
        (&["tabs", "2"], &["tab", "2"]),
        (&["tabs", "ABCDEF"], &["tab", "ABCDEF"]),
        (&["tabs", "--close"], &["close"]),
        (&["tabs", "--close", "2"], &["close", "2"]),
        (
            &["tabs", "--close", "ABCDEF", "--list"],
            &["close", "ABCDEF", "--list"],
        ),
        (&["tabs", "--close", "--list"], &["close", "--list"]),
        (&["tabs", "--quit"], &["close", "--browser"]),
        (&["tabs", "--tab", "2"], &["--tab", "2", "tabs"]),
        (&["--tab", "1", "tabs", "2"], &["--tab", "1", "tab", "2"]),
        (&["--tab", "2", "tabs", "--close"], &["--tab", "2", "close"]),
        (
            &["--tab", "2", "tabs", "--quit"],
            &["--tab", "2", "close", "--browser"],
        ),
    ];
    for &(new, old) in cases {
        let actual = parse(new).unwrap_or_else(|error| panic!("{new:?}: {error}"));
        let expected = parse(old).unwrap_or_else(|error| panic!("{old:?}: {error}"));
        assert_eq!(
            format!("{:?}", actual.command),
            format!("{:?}", expected.command),
            "{new:?}"
        );
        assert_eq!(actual.command.name(), expected.command.name(), "{new:?}");
        assert_eq!(actual.timeout_ms(), expected.timeout_ms(), "{new:?}");
        assert_eq!(actual.tab, expected.tab, "{new:?}");
        assert_eq!(actual.json, expected.json, "{new:?}");
        assert_eq!(actual.cdp, expected.cdp, "{new:?}");
        assert_eq!(
            format!("{:?}", actual.dialog),
            format!("{:?}", expected.dialog),
            "{new:?}"
        );
    }
    assert_eq!(parse(&["do", "click", "e5"]).unwrap().timeout_ms(), 10_000);
    assert_eq!(parse(&["do", "click e5"]).unwrap().timeout_ms(), 120_000);
}

#[test]
fn conflicts_and_missing_arguments_are_usage_errors() {
    let conflicts: &[&[&str]] = &[
        &["see", "e5", "--find", "x"],
        &["see", "--find", "x", "--text"],
        &["see", "--find", "x", "--png"],
        &["see", "--find", "x", "-a"],
        &["see", "--find", "x", "--full"],
        &["see", "--find", "x", "--rows", "1"],
        &["see", "--find", "x", "--from", "1"],
        &["see", "--find", "x", "--to", "2"],
        &["see", "--text", "--section", "Header", "e5"],
        &["see", "--text", "--png"],
        &["see", "--text", "--all"],
        &["see", "--text", "--full"],
        &["see", "--png", "--all"],
        &["see", "--png", "--full"],
        &["see", "--png", "--rows", "1"],
        &["see", "--png", "--from", "1"],
        &["see", "--png", "--to", "1"],
        &["tabs", "--quit", "2"],
        &["tabs", "--quit", "--close"],
        &["tabs", "--quit", "--list"],
    ];
    for args in conflicts {
        let error = parse(args).unwrap_err();
        assert_eq!(
            error.kind(),
            ErrorKind::ArgumentConflict,
            "{args:?}: {error}"
        );
        assert!(error.to_string().contains("Usage:"), "{error}");
    }
    for args in [
        &["see", "--find"][..],
        &["see", "--role", "button"],
        &["see", "--section", "Header"],
        &["tabs", "--list"],
        &["do", "fill", "e5"],
    ] {
        let error = parse(args).unwrap_err();
        assert!(error.use_stderr(), "{args:?}: {error}");
    }
}

#[test]
fn unknown_do_verb_lists_the_allowed_verbs() {
    let error = parse(&["do", "poke", "e5"]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidSubcommand);
    let text = error.to_string();
    assert!(text.contains("unknown do verb 'poke'"), "{text}");
    assert!(text.contains(&STEP_VERBS.join(", ")), "{text}");
    assert!(text.contains("Usage: tabref do"), "{text}");
}

#[test]
fn help_lists_only_the_five_commands_and_the_setup_line() {
    let help = parse(&["--help"]).unwrap_err();
    assert_eq!(help.kind(), ErrorKind::DisplayHelp);
    let text = help.to_string();
    let commands: Vec<_> = text
        .lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(commands, ["open", "see", "do", "js", "tabs"], "{text}");
    assert!(
        text.lines().any(|line| line
            == "Setup: tabref connect --user-chrome | tabref skill | tabref daemon status"),
        "{text}"
    );
}
