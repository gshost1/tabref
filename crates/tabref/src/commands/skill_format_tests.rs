#![allow(clippy::unwrap_used, clippy::panic)]

use super::run_for;
use crate::cli::{DEFAULT_FORMAT, OutputFormat};

const SKILL_02: &str = include_str!("../../tests/golden/skill/02-skill.txt");
const SKILL_MORE_02: &str = include_str!("../../tests/golden/skill/02-skill-more.txt");

#[test]
fn the_02_skill_outputs_match_independent_base_goldens() {
    for (topic, golden) in [(None, SKILL_02), (Some("more"), SKILL_MORE_02)] {
        let outcome = run_for(OutputFormat::V02, topic);
        assert_eq!(outcome.data["skill"].as_str().unwrap(), golden);
        assert_eq!(format!("{}\n", outcome.text), golden);
    }
}

#[test]
fn skill_selection_is_wired_to_the_default_format() {
    for topic in [None, Some("more")] {
        assert_eq!(super::run(topic), run_for(DEFAULT_FORMAT, topic));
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
        "steps after it did not run",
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
        "sent click [e12 button Pay], result unknown (<code>): {see} before you retry",
        "never blindly retry",
        "stale_ref",
        "cdp_node_gone",
        "notes line",
        "error <code>: <message>",
        "hint: <one suggestion>",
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
    ] {
        assert!(guide.contains(phrase), "{phrase}");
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
