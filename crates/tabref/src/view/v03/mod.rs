#![allow(dead_code, unused_imports, reason = "The command wiring follows in S2")]

mod body;
pub(crate) mod counter;
mod escaped;
mod find;
mod json;
mod lines;
mod metadata;
mod ref_book;
pub(crate) mod reply;
mod rows;
mod tokens;
mod view;

pub(crate) use find::render_find;
pub(crate) use json::{find_json, view_data, view_json};
pub(crate) use metadata::{is_untitled, redact_title};
pub(crate) use ref_book::{RefBook, RefError};
pub(crate) use view::{
    Rendered, RowWindow, ViewOptions, heading_root, named_section, render_main, render_view,
    section_root,
};

#[cfg(test)]
mod ref_book_tests;
