#![allow(clippy::unwrap_used, clippy::panic)]

use clap::{CommandFactory, Parser};

use super::{
    Cli, DEFAULT_FORMAT, OutputFormat, ParsedCli, command::Command, command_with_format_help,
};

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(std::iter::once("tabref").chain(args.iter().copied())).unwrap()
}

#[test]
fn format_help_is_visible_only_for_the_03_default() {
    for args in [&["tabref", "--help"][..], &["tabref", "open", "--help"]] {
        let help = |default| {
            command_with_format_help(ParsedCli::command(), default)
                .try_get_matches_from(args)
                .unwrap_err()
                .to_string()
        };
        assert!(!help(OutputFormat::V02).contains("--format"));
        let shown = help(OutputFormat::V03);
        assert!(
            shown
                .split_once("--format <0.2|0.3>")
                .is_some_and(|(_, description)| description
                    .trim_start()
                    .starts_with("Output format")),
            "{shown}"
        );
    }
}

#[test]
fn json_help_describes_the_03_envelope_only_for_the_03_default() {
    let help = |default| {
        command_with_format_help(ParsedCli::command(), default)
            .try_get_matches_from(["tabref", "--help"])
            .unwrap_err()
            .to_string()
    };
    assert!(
        help(OutputFormat::V02)
            .contains("Print the JSON envelope {version, ok, command, data|error}")
    );
    let shown = help(OutputFormat::V03)
        .split_whitespace()
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(shown.contains("Print JSON as version, ok, command, text, then data or error"));
    assert!(shown.contains("action replies add digest"));
    assert!(!shown.contains("{version, ok, command, data|error}"));
}

#[test]
fn the_02_help_matches_the_independent_base_golden() {
    let error = command_with_format_help(ParsedCli::command(), OutputFormat::V02)
        .try_get_matches_from(["tabref", "--help"])
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        include_str!("../../tests/golden/skill/02-help.txt")
    );
}

#[test]
fn parsing_uses_the_default_format_and_accepts_an_override() {
    assert_eq!(parse(&["skill"]).format, DEFAULT_FORMAT);
    assert_eq!(OutputFormat::default(), DEFAULT_FORMAT);
    assert_eq!(parse(&["skill", "--format=0.2"]).format, OutputFormat::V02);
    assert_eq!(parse(&["--format=0.3", "skill"]).format, OutputFormat::V03);
}

#[test]
fn shell_split_qualifiers_are_literal_names_and_pairs() {
    for verb in [
        "click",
        "double-click",
        "hover",
        "focus",
        "check",
        "uncheck",
    ] {
        for pair in [
            ["in", "row"],
            ["after", "Billing"],
            ["before", "Shipping"],
            ["nth", "2"],
        ] {
            let cli = parse(&[verb, "Edit", pair[0], pair[1]]);
            let target = match &cli.command {
                Command::Click { target }
                | Command::DoubleClick { target }
                | Command::Hover { target }
                | Command::Focus { target }
                | Command::Check { target }
                | Command::Uncheck { target } => target,
                _ => panic!("wrong command"),
            };
            assert_eq!(target, &format!("\"Edit\" {} \"{}\"", pair[0], pair[1]));
        }
    }
}

#[test]
fn value_commands_reserve_the_last_word() {
    for verb in ["fill", "type", "select"] {
        let cli = parse(&[verb, "Email", "in", "Billing", "a@b.c"]);
        let (target, value) = match &cli.command {
            Command::Fill { target, text } | Command::Type { target, text } => (target, text),
            Command::Select { target, option } => (target, option),
            _ => panic!("wrong command"),
        };
        assert_eq!(target, "\"Email\" in \"Billing\"");
        assert_eq!(value, "a@b.c");
    }
}

#[test]
fn malformed_extra_words_explain_quoting() {
    for args in [
        vec!["click", "Sign", "up"],
        vec!["hover", "Edit", "nth"],
        vec!["fill", "Email", "nth", "zero", "value"],
    ] {
        let error =
            Cli::try_parse_from(std::iter::once("tabref").chain(args.iter().copied())).unwrap_err();
        assert_eq!(error.exit_code(), 2);
        assert!(
            error
                .to_string()
                .contains(&format!("quote the whole target: tabref {} '", args[0])),
            "{error}"
        );
    }
}

#[test]
fn one_argument_keeps_its_original_spelling() {
    for target in [
        "Add to cart",
        "Edit nth 2",
        "e4",
        "button \"Save\"",
        "O'Reilly",
    ] {
        let cli = parse(&["click", target]);
        let Command::Click { target: actual } = &cli.command else {
            panic!("wrong command")
        };
        assert_eq!(actual, target);
    }
}

#[test]
fn grammar_in_the_first_argument_survives_trailing_qualifiers() {
    use crate::commands::target_spec::TargetSpec;

    for first in ["button \"Edit\"", "button 'Edit'", "\"Edit\""] {
        let cli = parse(&["click", first, "nth", "2", "in", "row"]);
        let Command::Click { target } = &cli.command else {
            panic!("wrong command")
        };
        assert_eq!(target, &format!("{first} nth \"2\" in \"row\""));
        let TargetSpec::Find(locator) = TargetSpec::from_arg(target).unwrap() else {
            panic!("wrong target")
        };
        assert_eq!(locator.name.as_deref(), Some("Edit"));
        assert_eq!(
            locator.role.as_deref(),
            first.starts_with("button").then_some("button")
        );
        assert_eq!(locator.nth, Some(2));
        assert_eq!(locator.scope.as_deref(), Some("row"));
    }
}

#[test]
fn qualifiers_preserve_literal_quotes_keywords_and_backslashes() {
    use crate::commands::target_spec::TargetSpec;

    let cli = parse(&[
        "click",
        "button",
        "nth",
        "2",
        "in",
        "O'Reilly \\\"Billing\\\"",
    ]);
    let Command::Click { target } = &cli.command else {
        panic!("wrong command")
    };
    let TargetSpec::Find(locator) = TargetSpec::from_arg(target).unwrap() else {
        panic!("wrong target")
    };
    assert_eq!(locator.name, None);
    assert_eq!(locator.role.as_deref(), Some("button"));
    assert_eq!(locator.nth, Some(2));
    assert_eq!(locator.scope.as_deref(), Some("O'Reilly \\\"Billing\\\""));
}

#[test]
fn optional_targets_options_and_upload_files_keep_their_places() {
    let cli = parse(&[
        "--json",
        "press",
        "Enter",
        "Email",
        "in",
        "Billing",
        "--timeout",
        "700",
    ]);
    assert!(cli.json);
    assert_eq!(cli.timeout, Some(700));
    let Command::Press { key, target } = &cli.command else {
        panic!("wrong command")
    };
    assert_eq!(key, "Enter");
    assert_eq!(target.as_deref(), Some("\"Email\" in \"Billing\""));
    let cli = parse(&["screenshot", "Save", "nth", "2", "--out", "image.png"]);
    let Command::Screenshot { target, out } = &cli.command else {
        panic!("wrong command")
    };
    assert_eq!(target.as_deref(), Some("\"Save\" nth \"2\""));
    assert_eq!(out.as_deref(), Some(std::path::Path::new("image.png")));
    let cli = parse(&["upload", "File", "in", "Billing", "one.txt", "two.txt"]);
    let Command::Upload { target, files } = &cli.command else {
        panic!("wrong command")
    };
    assert_eq!(target, "File");
    assert_eq!(
        files,
        &[
            std::path::PathBuf::from("in"),
            std::path::PathBuf::from("Billing"),
            std::path::PathBuf::from("one.txt"),
            std::path::PathBuf::from("two.txt")
        ]
    );
    for args in [vec!["press", "Enter"], vec!["screenshot"], vec!["scroll"]] {
        parse(&args);
    }
}

#[test]
fn scroll_accepts_qualified_elements_and_containers() {
    for args in [
        vec!["scroll", "Save", "in", "Billing"],
        vec!["scroll", "down", "Pane", "nth", "2"],
    ] {
        let cli = parse(&args);
        let Command::Scroll {
            direction, target, ..
        } = &cli.command
        else {
            panic!("wrong command")
        };
        if args[1] == "down" {
            assert_eq!(direction, "down");
            assert_eq!(target.as_deref(), Some("\"Pane\" nth \"2\""));
        } else {
            assert_eq!(direction, "\"Save\" in \"Billing\"");
            assert_eq!(target, &None);
        }
    }
}

#[test]
fn invalid_qualifier_pairs_do_not_become_names() {
    for tail in [
        vec!["in"],
        vec!["nth", "0"],
        vec!["nth", "-1"],
        vec!["nth", "many"],
        vec!["in", "row", "extra"],
        vec!["around", "row"],
    ] {
        let args = ["tabref", "click", "Edit"].into_iter().chain(tail);
        assert!(Cli::try_parse_from(args).is_err());
    }
    let error = Cli::try_parse_from(["tabref", "click", "Edit", "in", "row", "extra"]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("quote the whole target: tabref click 'Edit in row extra'"),
        "{error}"
    );
    let error = Cli::try_parse_from(["tabref", "click", "Edit", "nth"]).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("quote the whole target: tabref click 'Edit nth'"),
        "{error}"
    );
}

#[test]
fn required_targets_and_values_still_fail_when_missing() {
    for args in [
        vec!["click"],
        vec!["fill", "Email"],
        vec!["type", "Email"],
        vec!["select", "Size"],
    ] {
        assert!(Cli::try_parse_from(std::iter::once("tabref").chain(args)).is_err());
    }
    for verb in ["fill", "type", "select"] {
        let cli = parse(&[verb, "Email", ""]);
        let value = match &cli.command {
            Command::Fill { text, .. } | Command::Type { text, .. } => text,
            Command::Select { option, .. } => option,
            _ => panic!("wrong command"),
        };
        assert!(value.is_empty());
    }
}
