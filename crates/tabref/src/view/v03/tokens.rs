use std::fmt::Write as _;

use tabref_core::contract::{Control, redact_url};
use tabref_page::{cut_chars, escape_line, origin_of, resolve_href, squash};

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
    !control.role.is_empty() || !control.name.is_empty()
}

pub(super) fn control_token(control: &Control, number: Option<u32>, page_url: &str) -> String {
    let mut fields = Vec::new();
    if let Some(number) = number {
        fields.push(format!("e{number}"));
    }
    if control.role != "link" || control.href.is_none() {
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
            fields.push(role.to_owned());
        }
    }
    if !control.name.is_empty() {
        fields.push(escape_brackets(&cut_chars(&squash(&control.name), 80)));
    }
    if let Some(href) = &control.href {
        fields.push("->".to_owned());
        fields.push(short_address(page_url, href));
    }
    let mut output = fields.join(" ");
    if control
        .states
        .iter()
        .any(|state| matches!(state.as_str(), "type=password" | "protected" | "secure"))
    {
        if control.value.as_deref().is_none_or(str::is_empty) {
            output.push_str(" = \"\"");
        } else {
            output.push_str(" = \"••••\"");
        }
    } else if let Some(value) = &control.value {
        let value = value.replace("\r\n", "⏎").replace(['\n', '\r'], "⏎");
        let _ = write!(output, " = {}", quote(&cut_chars(&value, 80)));
    }
    if !control.options.is_empty() {
        output.push_str(" options: ");
        for (index, option) in control.options.iter().take(20).enumerate() {
            if index > 0 {
                output.push_str(" | ");
            }
            let label = escape_brackets(&cut_chars(&squash(&option.label), 40)).replace('|', "\\|");
            output.push_str(&label);
        }
        if control.options.len() > 20 {
            let _ = write!(output, " | … {} more", control.options.len() - 20);
        }
    }
    for &state in STATES {
        if control
            .states
            .iter()
            .any(|actual| actual == state || (state == "mixed" && actual == "indeterminate"))
        {
            let _ = write!(output, " ({state})");
        }
    }
    format!("[{output}]")
}

pub(super) fn quote(text: &str) -> String {
    format!("\"{}\"", escape_line(text, true))
}

pub(super) fn quote_label(text: &str) -> String {
    escape_brackets(&quote(text))
}

pub(super) fn escape_brackets(text: &str) -> String {
    text.replace('[', "\\[").replace(']', "\\]")
}

pub(super) fn short_address(page_url: &str, href: &str) -> String {
    let resolved = resolve_href(page_url, href);
    let page = page_url.split_once('#').map_or(page_url, |(page, _)| page);
    let short = if let Some((document, fragment)) = resolved.split_once('#')
        && document == page
    {
        format!("#{fragment}")
    } else {
        short_document_address(page_url, &redact_url(&resolved))
    };
    let mut escaped = String::new();
    for c in short.chars() {
        if matches!(c, '[' | ']' | ' ' | '"' | '|' | '\n' | '\r' | '\t') {
            let _ = write!(escaped, "%{:02X}", c as u32);
        } else {
            escaped.push(c);
        }
    }
    cut_chars(&escaped, 120)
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
