#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use tabref_core::RefStore;
use tabref_core::contract::NodeId;

use super::counter::{next_number, write_next_number};
use super::{RefBook, RefError, ViewOptions, render_view};

struct State(PathBuf);

impl State {
    fn new() -> Self {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(std::env::temp_dir().join(format!("tabref-v03-{}-{suffix}", std::process::id())))
    }

    fn store(&self) -> RefStore {
        RefStore::new(&self.0)
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn store_shares_counter_with_legacy_across_tabs_and_reloads() {
    let state = State::new();
    let store = state.store();
    let mut book = RefBook::open(store.clone(), "a");
    let first = NodeId(11_529_215_046_068_469_760);
    let second = NodeId(11_529_215_046_068_460_000);
    let mut numbers = book.numbering();
    assert_eq!(numbers.number(first), Some(1));
    assert_eq!(numbers.number(first), Some(1));
    assert_eq!(numbers.number(second), Some(2));
    numbers.finish();
    assert_eq!(next_number(&store), 3);
    write_next_number(&store, 4).unwrap();
    book.select_tab("b");
    let mut numbers = book.numbering();
    assert_eq!(numbers.number(first), Some(4));
    numbers.finish();
    assert!(book.take_error().is_none());

    let mut reloaded = RefBook::open(store.clone(), "a");
    assert_eq!(reloaded.resolve("a", "e1"), Ok(first));
    assert_eq!(reloaded.resolve("a", "e2"), Ok(second));
    assert_eq!(reloaded.resolve("b", "e4"), Ok(first));
    assert_eq!(reloaded.resolve("b", "e1"), Err(RefError::RefOtherTab));
    assert_eq!(reloaded.resolve("a", "e3"), Err(RefError::StaleRef));
    for malformed in ["e1x", "e01", "e", "x5"] {
        assert_eq!(reloaded.resolve("a", malformed), Err(RefError::Malformed));
    }
    assert_eq!(RefError::Malformed.to_string(), "ref_malformed");
    let mut numbers = reloaded.numbering();
    assert_eq!(numbers.number(first), Some(1));
    assert_eq!(numbers.number(NodeId(43)), Some(5));
    numbers.finish();
    assert_eq!(next_number(&store), 6);
}

#[test]
fn rendering_a_budget_cut_does_not_assign_the_control_it_hides() {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/golden/0.3/budget.json")).unwrap();
    let model: tabref_core::contract::PageModel =
        serde_json::from_value(value["model"].clone()).unwrap();
    let state = State::new();
    let store = state.store();
    let mut book = RefBook::open(store.clone(), &model.tab);
    let cut = render_view(&model, None, &ViewOptions::default(), &mut book);
    assert!(!cut.text.contains("After the budget"));
    assert_eq!(next_number(&store), 1);
    let all = render_view(
        &model,
        None,
        &ViewOptions {
            all: true,
            ..ViewOptions::default()
        },
        &mut book,
    );
    assert!(all.text.contains("[e1 button After the budget]"));
    assert_eq!(next_number(&store), 2);
}
