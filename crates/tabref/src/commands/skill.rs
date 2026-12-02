use serde_json::json;

use crate::cli::{DEFAULT_FORMAT, OutputFormat};
use crate::output::outcome::Outcome;

const SKILL: &str = include_str!("../skill/SKILL.md");
const SKILL_03: &str = include_str!("../skill/SKILL_03.md");
const SKILL_MORE: &str = include_str!("../skill/SKILL_MORE.md");
const SKILL_MORE_03: &str = include_str!("../skill/SKILL_MORE_03.md");

/// Prints the agent guide compiled into the binary; `more` prints the
/// rare commands kept out of it so the guide stays short.
pub(crate) fn run(topic: Option<&str>) -> Outcome {
    run_for(DEFAULT_FORMAT, topic)
}

fn run_for(format: OutputFormat, topic: Option<&str>) -> Outcome {
    let text = match (format, topic) {
        (OutputFormat::V02, None) => SKILL,
        (OutputFormat::V03, None) => SKILL_03,
        (OutputFormat::V02, Some(_)) => SKILL_MORE,
        (OutputFormat::V03, Some(_)) => SKILL_MORE_03,
    };
    Outcome::new(text.trim_end(), json!({ "skill": text }))
}

#[cfg(test)]
#[path = "skill_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "skill_format_tests.rs"]
mod format_tests;
