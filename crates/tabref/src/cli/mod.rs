pub(crate) mod command;
pub(crate) mod five;
mod qualifiers;

#[cfg(test)]
mod five_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod review_tests;

use std::ffi::OsString;

use clap::{Args, CommandFactory, FromArgMatches, Parser};
use tabref_cdp::DialogChoice;

use command::Command;

/// Read and drive Chrome from the shell. Start in one call: `tabref skill && tabref open <url>`.
///
/// `tabref skill` prints the short guide. `tabref open` prints the page with a
/// ref (e4) on each control; actions take a ref or a name the page shows
/// ("Save"). Commands talk to Chrome over the DevTools protocol.
#[derive(Debug, Parser)]
#[command(
    name = "tabref",
    version,
    max_term_width = 100,
    after_help = "Setup: tabref connect --user-chrome | tabref skill | tabref daemon status"
)]
pub(crate) struct ParsedCli {
    #[command(flatten)]
    globals: Globals,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Args)]
pub(crate) struct Globals {
    /// DevTools endpoint: a port, http://127.0.0.1:PORT or the browser's ws:// URL
    #[arg(long, global = true, env = "TABREF_CDP", value_name = "ENDPOINT")]
    pub(crate) cdp: Option<String>,
    /// Tab to act in: its index in 'tabs' or its target id
    #[arg(long, global = true, value_name = "TAB")]
    pub(crate) tab: Option<String>,
    /// Print the JSON envelope {version, ok, command, data|error}
    #[arg(long, global = true)]
    pub(crate) json: bool,
    /// Deadline for the whole command, in milliseconds (default 10000, and
    /// 120000 for a `do` batch)
    #[arg(long, global = true, value_name = "MS")]
    pub(crate) timeout: Option<u64>,
    /// How to answer the first confirm, prompt or leave-page dialog of the
    /// whole command, a `do` batch included: accept, dismiss, or
    /// accept=TEXT (for the first prompt). Alerts, and every other dialog,
    /// are accepted, as without it; so is a dialog that opens after a
    /// command ends, which the next command reports. Without the daemon
    /// (always on Windows) such a dialog blocks the page until it is
    /// answered in the browser
    #[arg(long, global = true, value_name = "ANSWER", value_parser = dialog_choice)]
    pub(crate) dialog: Option<DialogChoice>,
    /// Output format
    #[arg(
        long,
        global = true,
        value_enum,
        value_name = "FORMAT",
        default_value_t = DEFAULT_FORMAT,
        allow_hyphen_values = true
    )]
    pub(crate) format: OutputFormat,
}

pub(crate) const DEFAULT_FORMAT: OutputFormat = OutputFormat::V02;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum OutputFormat {
    #[value(name = "0.2")]
    V02,
    #[value(name = "0.3")]
    V03,
}

impl Default for OutputFormat {
    fn default() -> Self {
        DEFAULT_FORMAT
    }
}

pub(crate) fn is_format_error(error: &clap::Error) -> bool {
    use clap::error::{ContextKind, ContextValue, ErrorKind};

    error.kind() == ErrorKind::InvalidValue
        && matches!(
            error.get(ContextKind::InvalidArg),
            Some(ContextValue::String(arg)) if arg.starts_with("--format <")
        )
}

impl std::ops::Deref for ParsedCli {
    type Target = Globals;

    fn deref(&self) -> &Self::Target {
        &self.globals
    }
}

impl std::ops::DerefMut for ParsedCli {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.globals
    }
}

const TIMEOUT_MS: u64 = 10_000;
const DO_TIMEOUT_MS: u64 = 120_000;

impl ParsedCli {
    /// The command's deadline: `--timeout`, else 10 s, or 120 s for `do`.
    pub(crate) fn timeout_ms(&self) -> u64 {
        self.timeout.unwrap_or(match self.command {
            Command::Do { .. } => DO_TIMEOUT_MS,
            _ => TIMEOUT_MS,
        })
    }
}

#[derive(Debug)]
pub(crate) struct Cli(ParsedCli);

impl std::ops::Deref for Cli {
    type Target = ParsedCli;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Cli {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl clap::CommandFactory for Cli {
    fn command() -> clap::Command {
        command_with_format_help(ParsedCli::command(), DEFAULT_FORMAT)
    }

    fn command_for_update() -> clap::Command {
        command_with_format_help(ParsedCli::command_for_update(), DEFAULT_FORMAT)
    }
}

fn command_with_format_help(command: clap::Command, default: OutputFormat) -> clap::Command {
    let command = command
        .mut_arg("json", |arg| match default {
            OutputFormat::V02 => arg,
            OutputFormat::V03 => arg.help(
                "Print JSON as version, ok, command, text, then data or error; action replies add digest",
            ),
        })
        .mut_arg("format", |arg| match default {
            OutputFormat::V02 => arg.hide(true),
            OutputFormat::V03 => arg
                .value_name("0.2|0.3")
                .hide_possible_values(true)
                .hide_default_value(true),
        });
    five::command(qualifiers::command(command))
}

impl clap::FromArgMatches for Cli {
    fn from_arg_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        let mut globals = Globals::from_arg_matches(matches)?;
        if matches!(globals.format, OutputFormat::V03)
            && let Some(("see" | "snap" | "read", args)) = matches.subcommand()
            && ["from", "to"]
                .iter()
                .any(|arg| args.value_source(arg) == Some(clap::parser::ValueSource::CommandLine))
        {
            return Err(clap::Error::raw(
                clap::error::ErrorKind::InvalidValue,
                "--from and --to are not available in format 0.3; use --rows",
            ));
        }
        let command = if let Some(command) = five::desugar(matches, &mut globals.tab)? {
            command
        } else {
            let normalized = qualifiers::target(matches)?;
            let mut command = Command::from_arg_matches(matches)?;
            qualifiers::apply(&mut command, normalized)?;
            command
        };
        Ok(Self(ParsedCli { globals, command }))
    }

    fn update_from_arg_matches(&mut self, matches: &clap::ArgMatches) -> Result<(), clap::Error> {
        if matches!(matches.subcommand_name(), Some("see" | "tabs")) {
            self.0.globals.update_from_arg_matches(matches)?;
            if let Some(command) = five::desugar(matches, &mut self.0.globals.tab)? {
                self.command = command;
            }
            return Ok(());
        }
        let normalized = qualifiers::target(matches)?;
        self.0.update_from_arg_matches(matches)?;
        qualifiers::apply(&mut self.command, normalized)
    }
}

impl Parser for Cli {
    fn parse() -> Self {
        Self::parse_from(std::env::args_os())
    }

    fn try_parse() -> Result<Self, clap::Error> {
        Self::try_parse_from(std::env::args_os())
    }

    fn parse_from<I, T>(args: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        match Self::try_parse_from(args) {
            Ok(cli) => cli,
            Err(error) => error.exit(),
        }
    }

    fn try_parse_from<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        let args: Vec<OsString> = args.into_iter().map(Into::into).collect();
        let mut command = Self::command();
        let matches = five::matches(&mut command, &args)
            .map_err(|error| without_format_suggestion(error, &args))?;
        Self::from_arg_matches(&matches).map_err(|error| error.format(&mut command))
    }
}

fn without_format_suggestion(error: clap::Error, args: &[OsString]) -> clap::Error {
    use clap::error::{ContextKind, ContextValue, ErrorKind};

    if error.kind() != ErrorKind::UnknownArgument
        || !matches!(error.get(ContextKind::InvalidArg), Some(ContextValue::String(arg)) if arg.starts_with("--"))
    {
        return error;
    }
    const DIAGNOSTIC_FLAG: &str = "-F";
    let mut command = five::command(qualifiers::command(
        ParsedCli::command().mut_arg("format", |arg| arg.long(None::<&str>).short('F').hide(true)),
    ));
    let mut trailing = false;
    let diagnostic_args: Vec<_> = args
        .iter()
        .map(|arg| {
            if arg == "--" {
                trailing = true;
            }
            if !trailing && arg == "--format" {
                DIAGNOSTIC_FLAG.into()
            } else if !trailing
                && let Some(value) = arg.to_str().and_then(|arg| arg.strip_prefix("--format="))
            {
                format!("{DIAGNOSTIC_FLAG}={value}").into()
            } else {
                arg.clone()
            }
        })
        .collect();
    if let Err(base) = five::matches(&mut command, &diagnostic_args)
        && matches!(
            (base.get(ContextKind::InvalidArg), error.get(ContextKind::InvalidArg)),
            (Some(ContextValue::String(base)), Some(ContextValue::String(actual))) if base == actual
        )
    {
        return base;
    }
    error
}

fn dialog_choice(text: &str) -> Result<DialogChoice, String> {
    DialogChoice::parse(text).ok_or_else(|| {
        format!("'{text}' is not a dialog answer: use accept, accept=TEXT or dismiss")
    })
}
