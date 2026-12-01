use std::ffi::OsString;
use std::path::PathBuf;

use clap::{
    ArgAction, ArgMatches, Args, Command as ClapCommand, Error, FromArgMatches, error::ErrorKind,
    parser::ValueSource,
};
use tabref_page::Word;

use super::command::Command;
use super::qualifiers;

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
    fn from_cli(args: &ArgMatches) -> Result<Self, Error> {
        let mut see = Self::from_arg_matches(args)?;
        if see.png.is_some() {
            see.target = qualifiers::target_for("screenshot", args)?;
        } else if let Some(extra) = args
            .get_many::<String>("target")
            .and_then(|mut words| words.nth(1))
        {
            return Err(Error::raw(
                ErrorKind::UnknownArgument,
                format!("unexpected argument '{extra}' found"),
            ));
        }
        Ok(see)
    }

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
    /// Tab number or id to switch to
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
    let mut command = command
        .subcommand(
            see_command()
                .mut_arg("target", qualifiers::target_arg)
                .display_order(2),
        )
        .mut_subcommand("open", |sub| sub.display_order(1))
        .mut_subcommand("do", |sub| {
            sub.display_order(3)
                .override_usage("tabref do [OPTIONS] [STEPS]\n       tabref do VERB ARGS...")
                .after_help(format!("Step verbs: {}", STEP_VERBS.join(", ")))
        })
        .mut_subcommand("js", |sub| sub.display_order(4))
        .mut_subcommand("tabs", |sub| Tabs::augment_args(sub).display_order(5));
    command.build();
    command.mut_subcommand("help", |sub| sub.hide(true))
}

pub(super) fn desugar(
    args: &ArgMatches,
    tab_override: &mut Option<String>,
) -> Result<Option<Command>, Error> {
    match args.subcommand() {
        Some(("see", args)) => Ok(Some(See::from_cli(args)?.desugar())),
        Some(("tabs", args)) => {
            let tabs = Tabs::from_arg_matches(args)?;
            if tabs.target.is_some() && args.value_source("tab") == Some(ValueSource::CommandLine) {
                return Err(Error::raw(
                    ErrorKind::ArgumentConflict,
                    "the argument '[TAB]' cannot be used with '--tab <TAB>'",
                ));
            }
            Ok(Some(tabs.desugar(tab_override)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn see_step_command(args: &[Word]) -> Result<(Command, Vec<Word>), Error> {
    let mut parser = see_command().disable_help_flag(true);
    if args
        .iter()
        .take_while(|word| word.text != "--")
        .any(|word| word.text == "--text")
    {
        parser = parser.mut_arg("target", |arg| arg.num_args(1..).action(ArgAction::Append));
    }
    let matches = parser.try_get_matches_from(
        std::iter::once("see").chain(args.iter().map(|word| word.text.as_str())),
    )?;
    let target = if matches.get_flag("text") {
        let mut trailing = false;
        let argv: Vec<_> = args
            .iter()
            .flat_map(|word| {
                if !trailing && word.text == "--" {
                    trailing = true;
                    return [None, None];
                }
                let attached_value =
                    !trailing && word.text.starts_with("--") && word.text.contains('=');
                [Some(word), attached_value.then_some(word)]
            })
            .flatten()
            .collect();
        matches
            .indices_of("target")
            .into_iter()
            .flatten()
            .filter_map(|index| argv.get(index - 1).map(|word| (*word).clone()))
            .collect()
    } else {
        Vec::new()
    };
    Ok((See::from_arg_matches(&matches)?.desugar(), target))
}

pub(super) fn matches(command: &mut ClapCommand, args: &[OsString]) -> Result<ArgMatches, Error> {
    let batch = command.try_get_matches_from_mut(args);
    if batch.as_ref().is_ok() || batch.as_ref().is_err_and(|error| !error.use_stderr()) {
        return batch;
    }
    let Some(index) = args.iter().enumerate().skip(1).find_map(|(index, arg)| {
        (arg == "do"
            && command
                .clone()
                .try_get_matches_from(&args[..=index])
                .is_ok_and(|matches| matches.subcommand_name() == Some("do")))
        .then_some(index)
    }) else {
        return batch;
    };
    let Some(batch_parser) = command.find_subcommand("do") else {
        return batch;
    };
    let tail = DoTail::parse(batch_parser, &args[index + 1..]);
    let Some(&(offset, verb)) = tail.positional.first() else {
        return batch;
    };
    let step_option = command.find_subcommand(verb).is_some_and(|step| {
        tail.options
            .iter()
            .any(|flag| step.get_arguments().any(|arg| arg.get_long() == Some(flag)))
    });
    if verb == "-" || (tail.positional.len() == 1 && !(STEP_VERBS.contains(&verb) && step_option)) {
        return batch;
    }
    if !STEP_VERBS.contains(&verb) {
        if verb.chars().any(char::is_whitespace) {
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
    let verb_index = index + 1 + offset;
    command.try_get_matches_from_mut(
        args[..index]
            .iter()
            .chain([&args[verb_index]])
            .chain(args[index + 1..verb_index].iter())
            .chain(&args[verb_index + 1..]),
    )
}

struct DoTail<'a> {
    positional: Vec<(usize, &'a str)>,
    options: Vec<&'a str>,
}

impl<'a> DoTail<'a> {
    fn parse(batch: &ClapCommand, args: &'a [OsString]) -> Self {
        let mut tail = Self {
            positional: Vec::new(),
            options: Vec::new(),
        };
        let mut words = args.iter().enumerate();
        let mut trailing = false;
        while let Some((offset, word)) = words.next() {
            let Some(word) = word.to_str() else { continue };
            if trailing
                || word == "-"
                || !word.starts_with('-')
                || word.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
            {
                tail.positional.push((offset, word));
            } else if word == "--" {
                trailing = true;
            } else if let Some(flag) = word.strip_prefix("--") {
                let (flag, attached) = flag
                    .split_once('=')
                    .map_or((flag, false), |(flag, _)| (flag, true));
                let arg = batch
                    .get_arguments()
                    .find(|arg| arg.get_long() == Some(flag));
                if let Some(arg) = arg {
                    if arg.get_action().takes_values() && !attached {
                        words.next();
                    }
                } else {
                    tail.options.push(flag);
                }
            }
        }
        tail
    }
}
