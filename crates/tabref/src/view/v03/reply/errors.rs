use serde_json::Value;
use tabref_core::contract::{Control, PageModel, Refusal, RefusalCode};
use tabref_page::{cut_chars, escape_line, squash};

use super::super::RefBook;
use super::super::body::{Node, find};
use super::super::tokens::{escape_brackets, quote_label, retired_token};
use super::page_text::token as control_token;
mod legacy;
mod locate;
pub(crate) use legacy::{refusal_details, refusal_text};

#[derive(Clone, Debug, serde::Deserialize)]
pub(crate) struct ErrorText {
    pub(crate) message: String,
    pub(crate) hint: Option<String>,
}

pub(crate) enum ErrorInput<'a> {
    Code(&'a str, ErrorText),
    TabBusy,
    MalformedRef(&'a str),
    WaitTimeout { text: &'a str, seconds: f64 },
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
                line(wait_timeout_message(text, seconds), None),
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

fn wait_timeout_message(text: &str, seconds: f64) -> String {
    let seconds = format!("{seconds:.1}");
    let seconds = seconds.strip_suffix(".0").unwrap_or(&seconds);
    format!("{} did not appear in {seconds}s", quote_label(text).text)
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
        LocateNotFound | LocateAmbiguous => locate::display(refusal, context, &mut show_update)?,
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
                "{} takes {}, not {}",
                field("verb")?,
                field("expected").unwrap_or("a control"),
                field("target_kind")?
            ),
            None,
        ),
        LocateScopeNotFound => line(
            format!("no text {} to look near", quote_label(field("scope")?).text),
            None,
        ),
        LocateNotInRecord => line(
            format!(
                "the row or record holding {} has no element matching {}",
                quote_label(field("scope")?).text,
                escape_brackets(field("query")?)
            ),
            None,
        ),
        StaleRef | CdpNodeGone if refusal.code == StaleRef || target_is_ref => {
            let target = context.target?;
            let number = remember_subject(context, target);
            let old = retired_token(target, number);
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
                message: stale_message(&reference, Some(&old)),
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
        CdpNodeNotRendered => {
            let subject = context.target.map_or_else(
                || "that element".to_owned(),
                |target| token(context, target).0,
            );
            line(
                format!("{subject} has no rendered box to act on"),
                Some("tabref see"),
            )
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
    super::super::json::replace_node_ids(&mut details, &context.model.tab, context.refs);
    Some(ErrorDisplay {
        code: code.to_owned(),
        text,
        details,
        show_update,
    })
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

pub(crate) fn stale_message(reference: &str, old: Option<&str>) -> String {
    match old {
        Some(old) => format!("{reference} is gone (was {old})"),
        None => format!("{reference} is gone"),
    }
}

fn token(context: &mut RefusalContext<'_>, control: &Control) -> (String, Option<u32>) {
    let number = remember_subject(context, control);
    (control_token(control, number, &context.model.url), number)
}

fn remember_subject(context: &mut RefusalContext<'_>, control: &Control) -> Option<u32> {
    context.refs.select_tab(&context.model.tab);
    let mut numbers = context.refs.numbering();
    let number = if control.addressable {
        numbers.number(control.id)
    } else {
        None
    };
    numbers.finish();
    context.refs.remember_control(control, &context.model.tab);
    number
}

#[cfg(test)]
#[path = "errors/target_kind_tests.rs"]
mod target_kind_tests;

#[cfg(test)]
#[path = "errors/node_gone_tests.rs"]
mod node_gone_tests;

#[cfg(test)]
mod timeout_tests {
    use super::*;

    #[test]
    fn wait_timeout_rounds_to_one_decimal_and_omits_zero_fraction() {
        for (ms, expected) in [(2250, "2.2"), (1001, "1"), (2500, "2.5"), (3000, "3")] {
            let message = wait_timeout_message("Ready", f64::from(ms) / 1000.0);
            assert_eq!(message, format!("\"Ready\" did not appear in {expected}s"));
        }
    }
}
