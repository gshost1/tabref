use std::fmt::Write as _;

use serde_json::Value;
use tabref_core::contract::{BlockKind, Control, PageModel, Refusal, RefusalCode};
use tabref_page::{cut_chars, escape_line, squash};

use super::super::RefBook;
use super::super::body::{Node, find};
use super::super::tokens::{escape_brackets, quote_label};
use super::page_text::token as control_token;
mod legacy;

#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct ErrorText {
    pub(crate) message: String,
    pub(crate) hint: Option<String>,
}

pub(crate) enum ErrorInput<'a> {
    Code(&'a str, ErrorText),
    TabBusy,
    MalformedRef(&'a str),
    WaitTimeout { text: &'a str, seconds: u64 },
    NoteTooLong,
    Usage(&'a str),
}

pub(crate) struct ErrorDisplay {
    pub(crate) code: String,
    pub(crate) text: ErrorText,
    pub(crate) details: Value,
    pub(crate) show_update: bool,
}

impl ErrorInput<'_> {
    pub(crate) fn display(self) -> ErrorDisplay {
        let (code, text, show_update) = match self {
            Self::Code(code, text) => (
                code,
                ErrorText {
                    message: legacy::rewrite_commands(&text.message),
                    hint: text.hint.as_deref().map(legacy::rewrite_commands),
                },
                false,
            ),
            Self::TabBusy => (
                "tab_busy",
                line(
                    "another command is acting in this tab",
                    Some("retry after it ends"),
                ),
                false,
            ),
            Self::MalformedRef(reference) => (
                "ref_malformed",
                line(
                    format!(
                        "{} is not a ref; refs look like e12",
                        quote_label(reference).text
                    ),
                    None,
                ),
                false,
            ),
            Self::WaitTimeout { text, seconds } => (
                "wait_timeout",
                line(
                    format!("{} did not appear in {seconds}s", quote_label(text).text),
                    None,
                ),
                true,
            ),
            Self::NoteTooLong => (
                "note_too_long",
                line("a note holds at most 80 characters", None),
                false,
            ),
            Self::Usage(error) => {
                let first = error.lines().next().unwrap_or_default();
                (
                    "usage",
                    line(
                        first.strip_prefix("error: ").unwrap_or(first),
                        Some("tabref --help"),
                    ),
                    false,
                )
            }
        };
        ErrorDisplay {
            code: code.to_owned(),
            text,
            details: Value::Null,
            show_update,
        }
    }
}

impl ErrorDisplay {
    pub(crate) fn with_engine_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    pub(crate) fn digest(&self) -> String {
        format!(
            "error {}: {}",
            self.code,
            escape_line(&self.text.message, false)
        )
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = vec![self.digest()];
        if let Some(hint) = &self.text.hint {
            lines.push(format!("hint: {}", escape_line(hint, false)));
        }
        lines
    }
}

pub(crate) struct RefusalContext<'a> {
    pub(crate) model: &'a PageModel,
    pub(crate) target: Option<&'a Control>,
    pub(crate) refs: &'a mut RefBook,
    pub(crate) fallback: Option<&'a ErrorText>,
}

pub(crate) fn display_refusal(
    refusal: &Refusal,
    context: &mut RefusalContext<'_>,
) -> Option<ErrorDisplay> {
    display_target_refusal(refusal, context, context.target.is_some())
}

pub(crate) fn display_target_refusal(
    refusal: &Refusal,
    context: &mut RefusalContext<'_>,
    target_is_ref: bool,
) -> Option<ErrorDisplay> {
    use RefusalCode::*;

    let engine_code = serde_json::to_value(refusal.code).ok()?;
    let code = match refusal.code {
        CdpOptionUnavailable => "option_unavailable",
        CdpOptionAmbiguous => "option_ambiguous",
        CdpNotEditable => "not_editable",
        _ => engine_code.as_str()?,
    };
    let mut details = refusal.details.clone();
    if Some(code) != engine_code.as_str() {
        if !details.is_object() {
            details = serde_json::json!({ "engine_details": details });
        }
        details["engine_code"] = engine_code.clone();
    }
    let mut show_update = false;
    let field = |name| refusal.details.get(name).and_then(Value::as_str);
    let number = |name| refusal.details.get(name).and_then(Value::as_u64);
    let words = |name| -> Option<Vec<&str>> {
        refusal
            .details
            .get(name)?
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect()
    };
    let text = match refusal.code {
        LocateNotFound | LocateAmbiguous => {
            let query = field("query")?;
            let mut candidates = Vec::new();
            for id in &refusal.candidates {
                match find(&context.model.body, *id).or_else(|| find(&context.model.dialogs, *id)) {
                    Some(Node::Control(control)) => candidates.push(token(context, control).0),
                    Some(Node::Block(block)) => {
                        let kind = match &block.kind {
                            BlockKind::Landmark(kind) => kind,
                            BlockKind::List => "list",
                            BlockKind::Table => "table",
                            _ => "block",
                        };
                        candidates.push(format!(
                            "[{kind} {}]",
                            escape_brackets(&squash(block.label.as_deref().unwrap_or("")))
                        ));
                    }
                    _ => {}
                }
            }
            let count = number("count").unwrap_or(refusal.candidates.len() as u64);
            match (refusal.code, field("kind") == Some("block")) {
                (LocateNotFound, true) => line(
                    format!(
                        "no scrollable block is labelled {}",
                        quote_label(query).text
                    ),
                    None,
                ),
                (LocateAmbiguous, true) => line(
                    format!(
                        "{count} blocks are labelled {}: {}",
                        quote_label(query).text,
                        candidates.join(", ")
                    ),
                    Some("tabref do scroll down <ref of a control inside it>"),
                ),
                (LocateNotFound, false) => {
                    let mut message = format!("no control matches {}", escape_brackets(query));
                    if candidates.is_empty() {
                        show_update = true;
                    } else {
                        let _ = write!(message, "; closest: {}", candidates.join(", "));
                    }
                    line(message, None)
                }
                _ => line(
                    format!(
                        "{count} controls match {}: {}",
                        escape_brackets(query),
                        candidates.join(", ")
                    ),
                    Some("add nth N or in \"<text near it>\""),
                ),
            }
        }
        LocateNthOutOfRange => line(
            format!(
                "{} nth {} asks past the {} matches",
                escape_brackets(field("query")?),
                number("nth")?,
                number("count")?
            ),
            None,
        ),
        TargetKind => line(
            format!(
                "{} takes a control, not {}",
                field("verb")?,
                field("target_kind")?
            ),
            None,
        ),
        LocateScopeNotFound => line(
            format!("no text {} to look near", quote_label(field("scope")?).text),
            None,
        ),
        StaleRef => {
            let target = context.target?;
            let (old, number) = token(context, target);
            let reference =
                number.map_or_else(|| "the target".to_owned(), |number| format!("e{number}"));
            let mut matching = context.model.ref_order.iter().filter_map(|entry| {
                let current = find(&context.model.body, entry.id)
                    .or_else(|| find(&context.model.dialogs, entry.id));
                match current {
                    Some(Node::Control(control))
                        if !target.stable.ambiguous && control.stable == target.stable =>
                    {
                        Some(control)
                    }
                    _ => None,
                }
            });
            let hint = matching
                .next()
                .filter(|_| matching.next().is_none())
                .map(|control| format!("fresh: {}", token(context, control).0));
            show_update = hint.is_none();
            ErrorText {
                message: format!("{reference} is gone (was {old})"),
                hint,
            }
        }
        RefOtherTab => {
            let tab = number("tab")?;
            show_update = true;
            ErrorText {
                message: format!(
                    "{} belongs to tab {tab}, not the current tab",
                    field("ref")?
                ),
                hint: Some(format!("tabref tabs {tab}")),
            }
        }
        ElementDisabled | ElementHidden | ElementReadonly | ElementZeroSize
        | ElementNotPressable | CdpNotEditable | CdpOptionUnavailable | CdpOptionAmbiguous
        | CdpClickIntercepted | CdpNodeGone => {
            let (subject, reference) = token(context, context.target?);
            match refusal.code {
                ElementDisabled => line(format!("{subject} is disabled"), None),
                ElementHidden => ErrorText {
                    message: format!("{subject} is not visible"),
                    hint: reference.map(|reference| format!("tabref do scroll e{reference}")),
                },
                ElementReadonly => line(format!("{subject} is read-only"), None),
                ElementZeroSize => line(format!("{subject} has no size on screen"), None),
                ElementNotPressable => line(format!("{subject} takes no input"), None),
                CdpNotEditable => line(format!("{subject} takes no text"), None),
                CdpOptionUnavailable => line(
                    format!(
                        "{subject} has no option {}; options: {}",
                        quote_label(field("query")?).text,
                        words("options")?
                            .iter()
                            .map(|option| option_label(option))
                            .collect::<Vec<_>>()
                            .join(" | ")
                    ),
                    None,
                ),
                CdpOptionAmbiguous => {
                    let options = words("options")?;
                    line(
                        format!(
                            "{} options of {subject} match {}: {}",
                            options.len(),
                            quote_label(field("query")?).text,
                            options
                                .iter()
                                .map(|option| option_label(option))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        None,
                    )
                }
                CdpClickIntercepted => {
                    let id = *refusal.candidates.first()?;
                    let Node::Control(other) = find(&context.model.body, id)
                        .or_else(|| find(&context.model.dialogs, id))?
                    else {
                        return None;
                    };
                    let (other, reference) = token(context, other);
                    ErrorText {
                        message: format!("another element covers {subject}: {other}"),
                        hint: reference.map(|reference| {
                            format!("close it first: tabref do click e{reference}")
                        }),
                    }
                }
                CdpNodeGone => {
                    show_update = true;
                    line(
                        format!("{subject} left the page before input was sent"),
                        None,
                    )
                }
                _ => return None,
            }
        }
        DeadlineBeforeSend => line(
            "the time limit ran out before anything was sent",
            Some("raise --timeout"),
        ),
        _ => refusal_text(refusal, context, target_is_ref)?,
    };
    if target_is_ref {
        legacy::clean_details(&mut details, context);
        if let Some(details) = details.get_mut("engine_details") {
            legacy::clean_details(details, context);
        }
    }
    Some(ErrorDisplay {
        code: code.to_owned(),
        text,
        details,
        show_update,
    })
}

pub(crate) fn refusal_text(
    refusal: &Refusal,
    context: &RefusalContext<'_>,
    target_is_ref: bool,
) -> Option<ErrorText> {
    if let Some(error) = &refusal.legacy {
        Some(if target_is_ref {
            legacy::display(error, context)
        } else {
            ErrorText {
                message: error.message.clone(),
                hint: error.suggestion.clone(),
            }
        })
    } else {
        let fallback = context.fallback?.clone();
        Some(if target_is_ref {
            legacy::render(fallback, Some(context), false)
        } else {
            fallback
        })
    }
}

pub(crate) fn refusal_details(
    refusal: &Refusal,
    context: &RefusalContext<'_>,
    target_is_ref: bool,
) -> Value {
    let mut details = refusal.details.clone();
    if target_is_ref {
        legacy::clean_details(&mut details, context);
    }
    details
}

fn option_label(option: &str) -> String {
    escape_brackets(&cut_chars(&squash(option), 40)).replace('|', "\\|")
}

fn line(message: impl Into<String>, hint: Option<&str>) -> ErrorText {
    ErrorText {
        message: message.into(),
        hint: hint.map(str::to_owned),
    }
}

fn token(context: &mut RefusalContext<'_>, control: &Control) -> (String, Option<u32>) {
    context.refs.select_tab(&context.model.tab);
    let mut numbers = context.refs.numbering();
    let number = if control.addressable {
        numbers.number(control.id)
    } else {
        None
    };
    numbers.finish();
    (control_token(control, number, &context.model.url), number)
}
