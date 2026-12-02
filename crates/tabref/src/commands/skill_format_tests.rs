#![allow(clippy::unwrap_used, clippy::panic)]

use clap::Parser;
use tabref_page::Word;

use super::run as run_for;
use crate::cli::Cli;
use crate::cli::{DEFAULT_FORMAT, OutputFormat};
use crate::commands::batch_step::BatchStep;
use crate::commands::do_step::split_value;
use crate::commands::step_words::{split_steps, split_words};
use crate::commands::target_spec::{TargetSpec, looks_like_ref};

const SKILL_02: &str = include_str!("../../tests/golden/skill/02-skill.txt");
const SKILL_MORE_02: &str = include_str!("../../tests/golden/skill/02-skill-more.txt");

fn do_examples(guide: &str) -> Vec<String> {
    let mut examples: Vec<String> = guide
        .split("tabref do <<'EOF'\n")
        .skip(1)
        .map(|rest| rest.split("\n    EOF").next().unwrap().to_owned())
        .collect();
    examples.extend(guide.split('`').skip(1).step_by(2).filter_map(|span| {
        span.strip_prefix("tabref do '")
            .and_then(|step| step.strip_suffix('\''))
            .map(str::to_owned)
    }));
    examples.extend(guide.split('`').skip(1).step_by(2).filter_map(|span| {
        span.strip_prefix("tabref ")
            .filter(|command| !command.starts_with("do "))
            .map(str::to_owned)
    }));
    examples
}

fn target_words(step: &BatchStep) -> Option<Vec<Word>> {
    let args = step.args();
    match step.verb().as_str() {
        "click" | "double-click" | "focus" | "hover" | "check" | "uncheck" => {
            (!args.is_empty()).then(|| args.to_vec())
        }
        "fill" | "type" | "select" => split_value(step).ok().map(|(aim, _)| aim.to_vec()),
        "upload" => args.split_last().map(|(_, aim)| aim.to_vec()),
        "press" => {
            let aim = args.get(1..).unwrap_or_default();
            let aim = aim.strip_prefix(&[Word::bare("in")]).unwrap_or(aim);
            (!aim.is_empty()).then(|| aim.to_vec())
        }
        "scroll" => {
            let direction = args.first().is_some_and(|word| {
                !word.quoted
                    && matches!(
                        word.text.to_ascii_lowercase().as_str(),
                        "down" | "up" | "left" | "right"
                    )
            });
            let aim = if direction {
                args.get(1..).unwrap_or_default()
            } else {
                args
            };
            let aim = aim.strip_prefix(&[Word::bare("in")]).unwrap_or(aim);
            (!aim.is_empty()).then(|| aim.to_vec())
        }
        _ => None,
    }
}

fn assert_example_target(words: &[Word], source: &str) {
    assert!(!words.is_empty(), "{source}: no target");
    assert!(
        !words.iter().any(|word| word.text.starts_with("css=")),
        "{source}: css= is not a 0.3 target"
    );
    let spec = TargetSpec::from_words(words).unwrap();
    let implied_ref = matches!(words, [only] if !only.quoted && looks_like_ref(&only.text));
    match (implied_ref, &spec) {
        (true, TargetSpec::Ref(_)) | (false, TargetSpec::Find(_)) => {}
        _ => panic!("{source}: target kind changed: {spec:?}"),
    }
    if let TargetSpec::Find(locator) = spec {
        assert!(
            !locator
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with("css=")),
            "{source}: css= is not a visible-name target"
        );
    }
}

#[test]
fn the_02_skill_outputs_match_independent_base_goldens() {
    for (topic, golden) in [(None, SKILL_02), (Some("more"), SKILL_MORE_02)] {
        let outcome = run_for(OutputFormat::V02, topic);
        assert_eq!(outcome.data["skill"].as_str().unwrap(), golden);
        assert_eq!(format!("{}\n", outcome.text), golden);
    }
}

#[test]
fn skill_follows_the_format_flag_and_else_the_default() {
    let skill = |args: &[&str]| {
        let cli =
            Cli::try_parse_from(std::iter::once("tabref").chain(args.iter().copied())).unwrap();
        crate::commands::run(&cli).unwrap().text
    };
    for (args, format, topic) in [
        (&["skill"][..], DEFAULT_FORMAT, None),
        (&["skill", "more"], DEFAULT_FORMAT, Some("more")),
        (&["--format", "0.3", "skill"], OutputFormat::V03, None),
        (
            &["skill", "more", "--format=0.3"],
            OutputFormat::V03,
            Some("more"),
        ),
        (&["--format", "0.2", "skill"], OutputFormat::V02, None),
        (
            &["skill", "more", "--format=0.2"],
            OutputFormat::V02,
            Some("more"),
        ),
    ] {
        assert_eq!(skill(args), run_for(format, topic).text, "{args:?}");
    }
}

#[test]
fn the_03_guide_covers_the_five_commands_and_operational_recovery() {
    let guide = run_for(OutputFormat::V03, None).text;
    assert!(
        guide.lines().count() <= 40,
        "{} lines",
        guide.lines().count()
    );
    for phrase in [
        "tabref open URL",
        "tabref see",
        "tabref do 'click \"Save\"'",
        "tabref js",
        "tabref tabs",
        "tabref skill more",
        "button \"Save\"",
        "nth N",
        "in \"<text>\"",
        "after \"<text>\"",
        "hint: add nth N or in \"<text near it>\"",
        "type T TEXT",
        "select T LABEL",
        "check T",
        "uncheck T",
        "press KEY [T]",
        "scroll down|T",
        "upload T FILE",
        "wait --text X",
        "1 step after it did not run",
        "<N> steps after it did not run",
        "tabref see --rows A-B",
        "tabref see --all",
        "tabref see --full",
        "views show them when read",
        "within a session",
        "no visible page change",
        "page changed: full view",
        "first look: full view",
        "12 change lines or 800 characters",
        "… 182 more changes (150 text, 30 added, 2 removed): tabref see",
        "only means the engine reported overflow",
        "page (untitled) <url>",
        "sent click [e12 button Pay], result unknown (<code>): tabref see before you retry",
        "never blindly retry",
        "stale_ref",
        "cdp_node_gone",
        "notes line",
        "error <code>: <message>",
        "hint: <one suggestion>",
        "hidden text too",
        "--format 0.2",
    ] {
        assert!(guide.contains(phrase), "{phrase}");
    }
}

#[test]
fn the_03_more_guide_is_selected_and_keeps_the_rare_topics() {
    let guide = run_for(OutputFormat::V03, Some("more")).text;
    assert_ne!(guide, run_for(OutputFormat::V02, Some("more")).text);
    for phrase in [
        "--user-chrome",
        "--profile DIR",
        "--download-dir DIR",
        "Electron",
        "wait --download",
        "tabref tabs",
        "focus T",
        "double-click T",
        "press KEY [T]",
        "tabref see --text",
        "tabref see --rows 21-40",
        "tabref see --png",
        "tabref tabs --quit",
        "upload T FILE",
        "… 40 more rows below: tabref do scroll down in \"Files\"",
        "settle: cap 5s, still changing",
        "settle: deadline, still changing",
        "note: the page was still rendering; tabref do wait --text <words you expect>, then tabref see",
        "keys `version`, `ok`, `command`, `text`, then `data` or `error`; action replies add `digest`",
        "the address contains it",
    ] {
        assert!(guide.contains(phrase), "{phrase}");
    }
}

#[test]
fn the_03_guides_substitute_spec_placeholders() {
    for topic in [None, Some("more")] {
        let guide = run_for(OutputFormat::V03, topic).text;
        for placeholder in [
            "{tool}",
            "{see}",
            "{find TEXT}",
            "{rows A-}",
            "{all}",
            "{full}",
            "{scroll}",
            "{cap}",
            "{subject}",
        ] {
            assert!(!guide.contains(placeholder), "{topic:?}: {placeholder}");
        }
    }
}

#[test]
fn the_03_target_examples_parse_as_the_kind_the_guide_names() {
    let guide = run_for(OutputFormat::V03, None).text;
    for (source, ref_kind, role) in [
        ("e4", true, None),
        ("\"Save\"", false, None),
        ("button \"Save\"", false, Some("button")),
    ] {
        assert!(
            guide
                .split('`')
                .skip(1)
                .step_by(2)
                .any(|span| span == source),
            "{source}"
        );
        let words = split_words(source).unwrap();
        let spec = TargetSpec::from_words(&words).unwrap();
        match (&spec, ref_kind) {
            (TargetSpec::Ref(reference), true) => assert_eq!(reference.as_str(), source),
            (TargetSpec::Find(locator), false) => {
                assert_eq!(locator.role.as_deref(), role);
                assert_eq!(locator.name.as_deref(), Some("Save"));
            }
            _ => panic!("{source} parsed as {spec:?}"),
        }
    }
}

#[test]
fn neither_03_guide_uses_css_selectors_anywhere() {
    for topic in [None, Some("more")] {
        let guide = run_for(OutputFormat::V03, topic).text;
        assert!(!guide.contains("css="), "{topic:?}: css= is legacy-only");
    }
}

#[test]
fn direct_command_examples_are_part_of_target_extraction() {
    let examples = do_examples("`tabref upload \"File\" report.csv`");
    assert!(examples.contains(&"upload \"File\" report.csv".to_owned()));
}

#[test]
fn every_03_guide_example_target_keeps_the_documented_target_kinds() {
    for topic in [None, Some("more")] {
        let guide = run_for(OutputFormat::V03, topic).text;
        let examples = do_examples(&guide);
        assert!(!examples.is_empty(), "{topic:?}");
        let mut checked = 0;
        for example in examples {
            for step in split_steps(&example).unwrap() {
                if let Some(words) = target_words(&step) {
                    assert_example_target(&words, &step.source);
                    checked += 1;
                }
            }
        }
        assert!(checked >= 1, "{topic:?}: {checked} targets checked");
    }
}

#[test]
fn neither_03_guide_names_legacy_commands_as_commands() {
    for topic in [None, Some("more")] {
        let guide = run_for(OutputFormat::V03, topic).text;
        for verb in ["snap", "find", "read", "click", "fill", "wait", "close"] {
            let command = format!("tabref {verb}");
            assert!(!guide.contains(&command), "{command}");
        }
        for line in guide.lines() {
            let step_list = line.starts_with("Steps:") || line.starts_with("More steps:");
            for span in line.split('`').skip(1).step_by(2) {
                let verb = span.split_whitespace().next().unwrap_or_default();
                if ["snap", "find", "read", "close"].contains(&verb) {
                    panic!("{line}: {span} names a legacy command");
                }
                if !step_list && ["click", "fill", "wait"].contains(&verb) {
                    panic!("{line}: {span} names a step outside a step list");
                }
            }
        }
    }
}
