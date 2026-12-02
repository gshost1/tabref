use tabref_core::contract::{Control, redact_url};
use tabref_page::{cut_chars, escape_line, origin_of, resolve_href, shown_value, squash};

use super::escaped::Escaped;

pub(super) const CONTROL_NAME_MAX: usize = 80;

const STATES: &[&str] = &[
    "focused",
    "selected",
    "checked",
    "mixed",
    "expanded",
    "collapsed",
    "disabled",
    "readonly",
    "required",
    "invalid",
];

pub(super) fn has_token(control: &Control) -> bool {
    !control.role.is_empty() || !control.name.is_empty() || control.href.is_some()
}

fn control_identity(control: &Control, number: Option<u32>, show_role: bool) -> Escaped {
    let mut output = Escaped::from("[".to_owned());
    if let Some(number) = number {
        output.push_str(&format!("e{number}"));
    }
    if show_role {
        let role = match control.role.as_str() {
            "textfield" | "searchbox" => "textbox",
            "combobox" | "listbox" => "select",
            "radiobutton" => "radio",
            "spinbutton" | "incrementor" => "stepper",
            "menuitemcheckbox" | "menuitemradio" => "menuitem",
            "option" => "item",
            role => role,
        };
        if !role.is_empty() {
            field_space(&mut output);
            output.push_str(role);
        }
    }
    if !control.name.is_empty() {
        field_space(&mut output);
        output.push_page_text(&cut_chars(&squash(&control.name), CONTROL_NAME_MAX), false);
    }
    output
}

pub(super) fn retired_token(control: &Control, number: Option<u32>) -> String {
    let mut output = control_identity(control, number, true);
    output.push_str("]");
    output.text
}

pub(super) fn control_token(
    control: &Control,
    number: Option<u32>,
    page_url: &str,
    full: bool,
) -> Escaped {
    format_control(control, number, page_url, ControlOptions::for_view(full))
}

pub(super) fn token_without_options(
    control: &Control,
    number: Option<u32>,
    page_url: &str,
) -> String {
    format_control(control, number, page_url, ControlOptions::Omit).text
}

#[derive(Clone, Copy)]
pub(super) enum ControlOptions {
    Compact,
    Full,
    Omit,
}

impl ControlOptions {
    pub(super) fn for_view(full: bool) -> Self {
        if full { Self::Full } else { Self::Compact }
    }
}

pub(super) fn format_control(
    control: &Control,
    number: Option<u32>,
    page_url: &str,
    options: ControlOptions,
) -> Escaped {
    let mut output = control_identity(
        control,
        number,
        control.role != "link" || control.href.is_none(),
    );
    if let Some(href) = &control.href {
        field_space(&mut output);
        output.push_str("-> ");
        output.append(&short_address(page_url, href));
    }
    if control
        .states
        .iter()
        .any(|state| matches!(state.as_str(), "type=password" | "protected" | "secure"))
    {
        output.push_str(" = \"");
        output.push_str(&shown_value(true, control.value.as_deref().unwrap_or("")));
        output.push_str("\"");
    } else if let Some(value) = &control.value {
        output.push_str(" = ");
        output.append(&quote_value(value, 80));
    }
    if !matches!(options, ControlOptions::Omit) && !control.options.is_empty() {
        let full = matches!(options, ControlOptions::Full);
        output.push_str(" options: ");
        let count = if full { control.options.len() } else { 20 };
        for (index, option) in control.options.iter().take(count).enumerate() {
            if index > 0 {
                output.push_str(" | ");
            }
            let mut label = squash(&option.label);
            if !full {
                label = cut_chars(&label, 40);
            }
            for (index, part) in label.split('|').enumerate() {
                if index > 0 {
                    output.push_escape("\\|");
                }
                output.push_page_text(part, false);
            }
        }
        if control.options.len() > count {
            output.push_str(&format!(" | … {} more", control.options.len() - count));
        }
    }
    for &state in STATES {
        if control
            .states
            .iter()
            .any(|actual| actual == state || (state == "mixed" && actual == "indeterminate"))
        {
            output.push_str(&format!(" ({state})"));
        }
    }
    output.push_str("]");
    output
}

fn field_space(output: &mut Escaped) {
    if output.text.len() > 1 {
        output.push_str(" ");
    }
}

pub(super) fn quote(text: &str) -> String {
    format!("\"{}\"", escape_line(text, true))
}

pub(super) fn quote_label(text: &str) -> Escaped {
    let mut label = Escaped::default();
    label.push_quoted(&squash(text), true);
    label
}

pub(super) fn quote_value(value: &str, limit: usize) -> Escaped {
    let value = value.replace("\r\n", "⏎").replace(['\n', '\r'], "⏎");
    let mut quoted = Escaped::default();
    quoted.push_quoted(&cut_chars(&value, limit), true);
    quoted
}

pub(super) fn escape_brackets(text: &str) -> String {
    text.replace('[', "\\[").replace(']', "\\]")
}

pub(super) fn short_address(page_url: &str, href: &str) -> Escaped {
    let resolved = resolve_href(page_url, href);
    let page = page_url.split_once('#').map_or(page_url, |(page, _)| page);
    let short = if let Some((document, fragment)) = resolved.split_once('#')
        && document == page
    {
        format!("#{fragment}")
    } else {
        short_document_address(page_url, &redact_url(&resolved))
    };
    escape_address(&short)
}

fn escape_address(short: &str) -> Escaped {
    const LIMIT: usize = 120;
    let mut escaped = Escaped::default();
    let mut count = 0;
    let mut keep = 0;
    let mut chars = short.char_indices();
    while let Some((offset, c)) = chars.next() {
        if c == '%'
            && let Some(hex) = short.as_bytes().get(offset + 1..offset + 3)
            && hex.iter().all(u8::is_ascii_hexdigit)
        {
            escaped.push_str(&short[offset..offset + 3]);
            chars.nth(1);
            count += 3;
        } else if matches!(c, '[' | ']' | ' ' | '"' | '|' | '\n' | '\r' | '\t') {
            escaped.push_escape(&format!("%{:02X}", c as u32));
            count += 1;
        } else {
            escaped.push_str(&short[offset..offset + c.len_utf8()]);
            count += 1;
        }
        if count > LIMIT {
            escaped.text.truncate(keep);
            escaped.extra.retain(|offset| *offset < keep);
            escaped.push_str("…");
            break;
        }
        if count < LIMIT {
            keep = escaped.text.len();
        }
    }
    escaped
}

fn short_document_address(page_url: &str, safe: &str) -> String {
    match origin_of(safe) {
        Some(origin) if Some(origin) == origin_of(page_url) => {
            let path = &safe[origin.len()..];
            if path.starts_with('/') {
                path.to_owned()
            } else {
                format!("/{path}")
            }
        }
        Some(_) => safe
            .split_once("://")
            .map_or(safe, |(_, short)| short)
            .to_owned(),
        None => safe.to_owned(),
    }
}
