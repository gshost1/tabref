use std::ffi::OsString;
use std::path::PathBuf;

use clap::{ArgMatches, Args, Command as ClapCommand, Error, FromArgMatches, error::ErrorKind};

use super::command::Command;

pub(super) const STEP_VERBS: &[&str] = &[
    "click",
    "double-click",
    "fill",
    "type",
    "select",
    "check",
    "uncheck",
    "press",
    "focus",
    "hover",
    "scroll",
    "upload",
    "wait",
];

#[derive(Debug, Args)]
struct See {
    #[arg(value_name = "REF")]
    target: Option<String>,
    /// Search the whole page for text
    #[arg(long, num_args = 1.., conflicts_with_all = ["target", "text", "png", "all", "full", "rows", "from", "to"])]
    find: Option<Vec<String>>,
    /// Only search nodes of this role
    #[arg(long, requires = "find")]
    role: Option<String>,
    /// Read the main content, a section, or one element as text
    #[arg(long, conflicts_with_all = ["png", "all", "full"])]
    text: bool,
    /// Read the section under this heading
    #[arg(
        long,
        requires = "text",
        conflicts_with = "target",
        value_name = "HEADING"
    )]
    section: Option<String>,
    /// Save a screenshot of the visible page or the given ref
    #[arg(long, num_args = 0..=1, require_equals = true, value_name = "FILE", conflicts_with_all = ["all", "full", "rows", "from", "to"])]
    png: Option<Option<PathBuf>>,
    /// Include navigation, header and footer in the snapshot
    #[arg(short, long)]
    all: bool,
    /// Print every line of the snapshot whole
    #[arg(long)]
    full: bool,
    /// Rows of long tables and lists to print
    #[arg(long, value_name = "FROM-TO")]
    rows: Option<String>,
    /// Start at this line
    #[arg(long, value_name = "LINE", default_value_t = 1)]
    from: usize,
    /// Stop after this line
    #[arg(long, value_name = "LINE")]
    to: Option<usize>,
}

impl See {
    fn desugar(self) -> Command {
        if let Some(text) = self.find {
            Command::Find {
                text,
                role: self.role,
            }
        } else if self.text {
            Command::Read {
                main: self.target.is_none() && self.section.is_none(),
                target: self.target,
                section: self.section,
                rows: self.rows,
                from: self.from,
                to: self.to,
            }
        } else if let Some(out) = self.png {
            Command::Screenshot {
                target: self.target,
                out,
            }
        } else {
            Command::Snap {
                root: self.target,
                all: self.all,
                full: self.full,
                rows: self.rows,
                from: self.from,
                to: self.to,
            }
        }
    }
}

#[derive(Debug, Args)]
struct Tabs {
    #[arg(value_name = "TAB", conflicts_with = "quit")]
    target: Option<String>,
    /// Close the given tab, or the current tab if none is given
    #[arg(long, conflicts_with = "quit")]
    close: bool,
    /// List the tabs left after closing
    #[arg(long, requires = "close", conflicts_with = "quit")]
    list: bool,
    /// Quit the browser started by 'open --launch'
    #[arg(long)]
    quit: bool,
}

impl Tabs {
    fn desugar(self, tab_override: &mut Option<String>) -> Command {
        if let Some(target) = &self.target {
            *tab_override = Some(target.clone());
        }
        if self.close || self.quit {
            Command::Close {
                tab: tab_override.clone(),
                browser: self.quit,
                list: self.list,
            }
        } else if let Some(tab) = self.target {
            Command::Tab { tab }
        } else {
            Command::Tabs
        }
    }
}

fn see_command() -> ClapCommand {
    See::augment_args(
        ClapCommand::new("see").about("Inspect the page, find text, or save a screenshot"),
    )
}

pub(super) fn command(command: ClapCommand) -> ClapCommand {
    command
        .subcommand(see_command().display_order(2))
        .mut_subcommand("open", |sub| sub.display_order(1))
        .mut_subcommand("do", |sub| {
            sub.display_order(3)
                .override_usage("tabref do [OPTIONS] [STEPS]\n       tabref do VERB ARGS...")
                .after_help(format!("Step verbs: {}", STEP_VERBS.join(", ")))
        })
        .mut_subcommand("js", |sub| sub.display_order(4))
        .mut_subcommand("tabs", |sub| Tabs::augment_args(sub).display_order(5))
}

pub(super) fn desugar(
    args: &ArgMatches,
    tab_override: &mut Option<String>,
) -> Result<Option<Command>, Error> {
    match args.subcommand() {
        Some(("see", args)) => Ok(Some(See::from_arg_matches(args)?.desugar())),
        Some(("tabs", args)) => Ok(Some(Tabs::from_arg_matches(args)?.desugar(tab_override))),
        _ => Ok(None),
    }
}

pub(crate) fn see_step_command(args: impl IntoIterator<Item = String>) -> Result<Command, Error> {
    let matches = see_command()
        .disable_help_flag(true)
        .try_get_matches_from(std::iter::once("see".to_owned()).chain(args))?;
    Ok(See::from_arg_matches(&matches)?.desugar())
}

pub(super) fn matches(command: &mut ClapCommand, args: &[OsString]) -> Result<ArgMatches, Error> {
    let batch = command.try_get_matches_from_mut(args);
    if batch.as_ref().is_ok_and(|matches| {
        matches.subcommand_matches("do").is_none_or(|step| {
            step.value_source("step_timeout") == Some(clap::parser::ValueSource::CommandLine)
        })
    }) {
        return batch;
    }
    let Some((index, verb)) = args
        .windows(3)
        .enumerate()
        .skip(1)
        .filter_map(|(index, words)| {
            let verb = words[1].to_str()?;
            (words[0] == "do" && !verb.starts_with('-')).then_some((index, verb))
        })
        .find(|(index, _)| {
            command
                .clone()
                .try_get_matches_from(&args[..=*index])
                .is_ok_and(|matches| matches.subcommand_name() == Some("do"))
        })
    else {
        return batch;
    };
    if !STEP_VERBS.contains(&verb) {
        if batch.is_ok() {
            return batch;
        }
        let error = Error::raw(
            ErrorKind::InvalidSubcommand,
            format!(
                "unknown do verb '{verb}'; expected one of: {}",
                STEP_VERBS.join(", ")
            ),
        );
        return Err(
            if let Some(subcommand) = command.find_subcommand_mut("do") {
                error.format(subcommand)
            } else {
                error.format(command)
            },
        );
    }
    command.try_get_matches_from_mut(
        args.iter()
            .enumerate()
            .filter_map(|(i, arg)| (i != index).then_some(arg)),
    )
}
