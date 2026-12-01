use tabref_core::AppError;

use super::{ErrorText, RefusalContext, control_token, escape_brackets};

pub(super) fn display(error: &AppError, context: &RefusalContext<'_>) -> Option<ErrorText> {
    let replace = |text: &str| {
        let text = rewrite_commands(text);
        if !text.contains("{subject}") && !text.contains("{ref}") {
            return Some(escape_brackets(&text));
        }
        let target = context.target?;
        let number = context.refs.number(&context.model.tab, target.id);
        let subject = control_token(target, number, &context.model.url);
        let reference = number.map(|number| format!("e{number}"));
        let reference = reference.as_deref().unwrap_or(&subject);
        let mut output = String::new();
        let mut rest = text.as_str();
        while let Some(position) = rest.find('{') {
            output.push_str(&escape_brackets(&rest[..position]));
            rest = &rest[position..];
            if let Some(tail) = rest.strip_prefix("{subject}") {
                output.push_str(&subject);
                rest = tail;
            } else if let Some(tail) = rest.strip_prefix("{ref}") {
                output.push_str(reference);
                rest = tail;
            } else {
                output.push('{');
                rest = &rest[1..];
            }
        }
        output.push_str(&escape_brackets(rest));
        Some(output)
    };
    Some(ErrorText {
        message: replace(&error.message)?,
        hint: error.suggestion.as_deref().and_then(replace),
    })
}

pub(super) fn rewrite(text: ErrorText) -> ErrorText {
    ErrorText {
        message: rewrite_commands(&text.message),
        hint: text.hint.as_deref().map(rewrite_commands),
    }
}

fn rewrite_commands(mut text: &str) -> String {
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
