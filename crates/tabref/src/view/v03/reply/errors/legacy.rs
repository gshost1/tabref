use serde_json::Value;
use tabref_core::AppError;
use tabref_core::contract::Refusal;

use super::{ErrorText, RefusalContext, control_token, escape_brackets};

#[cfg(test)]
#[path = "legacy_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "not_rendered_tests.rs"]
mod not_rendered_tests;

pub(crate) fn refusal_text(
    refusal: &Refusal,
    context: &RefusalContext<'_>,
    target_is_ref: bool,
) -> Option<ErrorText> {
    if let Some(error) = &refusal.legacy {
        Some(if target_is_ref {
            display(error, context)
        } else {
            ErrorText {
                message: error.message.clone(),
                hint: error.suggestion.clone(),
            }
        })
    } else {
        let fallback = context.fallback?.clone();
        Some(if target_is_ref {
            render(fallback, Some(context), false)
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
        clean_details(&mut details, context);
    }
    super::super::super::json::replace_node_ids(&mut details, &context.model.tab, context.refs);
    details
}

pub(super) fn display(error: &AppError, context: &RefusalContext<'_>) -> ErrorText {
    let text = ErrorText {
        message: error.message.clone(),
        hint: error.suggestion.clone(),
    };
    render(text, Some(context), true)
}

pub(super) fn render(
    text: ErrorText,
    context: Option<&RefusalContext<'_>>,
    brackets: bool,
) -> ErrorText {
    let subject = context.and_then(|context| {
        context.target.map(|target| {
            let number = context.refs.number(&context.model.tab, target.id);
            let subject = control_token(target, number, &context.model.url);
            let reference = number.map(|number| format!("e{number}"));
            (subject, reference)
        })
    });
    let (subject, reference) = subject
        .as_ref()
        .map_or(("the target", "the target"), |(subject, reference)| {
            (subject.as_str(), reference.as_deref().unwrap_or(subject))
        });
    let replace = |text: &str| {
        let text = rewrite_commands(text);
        let literal = |output: &mut String, text: &str| {
            if brackets {
                output.push_str(&escape_brackets(text));
            } else {
                output.push_str(text);
            }
        };
        let mut output = String::new();
        let mut rest = text.as_str();
        while let Some(position) = rest.find('{') {
            literal(&mut output, &rest[..position]);
            rest = &rest[position..];
            if let Some(tail) = rest.strip_prefix("{subject}") {
                output.push_str(subject);
                rest = tail;
            } else if let Some(tail) = rest.strip_prefix("{ref}") {
                output.push_str(reference);
                rest = tail;
            } else if let Some(tail) = rest.strip_prefix("{fresh}") {
                rest = tail;
            } else {
                output.push('{');
                rest = &rest[1..];
            }
        }
        literal(&mut output, rest);
        if text.contains("{fresh}") {
            output.truncate(output.trim_end().len());
        }
        output
    };
    ErrorText {
        message: replace(&text.message),
        hint: text
            .hint
            .as_deref()
            .map(replace)
            .filter(|hint| !hint.is_empty()),
    }
}

pub(super) fn clean_details(details: &mut Value, context: &RefusalContext<'_>) {
    let Some(fields) = details.as_object_mut() else {
        return;
    };
    for key in ["message", "hint", "suggestion", "report_error"] {
        if let Some(Value::String(text)) = fields.get_mut(key) {
            *text = render(
                ErrorText {
                    message: std::mem::take(text),
                    hint: None,
                },
                Some(context),
                false,
            )
            .message;
        }
    }
}

pub(super) fn rewrite_commands(mut text: &str) -> String {
    let mut output = String::new();
    while let Some(i) = text.find("tabref ") {
        let start = i + "tabref ".len();
        output.push_str(&text[..start]);
        let has_boundary =
            i == 0 || !text[..i].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-'));
        text = &text[start..];
        if !has_boundary {
            continue;
        }
        let end = text
            .find(|c: char| !c.is_alphanumeric() && !matches!(c, '-' | '_'))
            .unwrap_or(text.len());
        let verb = &text[..end];
        match verb {
            "snap" => output.push_str("see"),
            "find" => output.push_str("see --find"),
            "read" => output.push_str("see --text"),
            "screenshot" => output.push_str("see --png"),
            "close" => output.push_str("tabs --close"),
            "quit" => output.push_str("tabs --quit"),
            "tab" => output.push_str("tabs"),
            "click" | "double-click" | "fill" | "type" | "append" | "select" | "check"
            | "uncheck" | "press" | "focus" | "hover" | "scroll" | "upload" | "wait" => {
                output.push_str("do ");
                output.push_str(verb);
            }
            _ => output.push_str(verb),
        }
        text = &text[end..];
    }
    output.push_str(text);
    output
}
