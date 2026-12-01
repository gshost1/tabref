#![allow(clippy::unwrap_used)]

use std::fs::{self, OpenOptions, TryLockError};
use std::path::PathBuf;
use std::sync::Barrier;
use std::time::{SystemTime, UNIX_EPOCH};

use tabref_core::RefStore;
use tabref_core::contract::NodeId;

use super::counter::{allocate, next_number, write_next_number};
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
fn ref_book_and_legacy_allocator_share_the_counter_lock() {
    let state = State::new();
    let store = state.store();
    let mut book = RefBook::open(store.clone(), "a");
    let mut numbers = book.numbering();
    assert_eq!(numbers.number(NodeId(42)), Some(1));
    let path = state.0.join("refs-next.lock");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let probe = OpenOptions::new().write(true).open(path).unwrap();
    assert!(matches!(probe.try_lock(), Err(TryLockError::WouldBlock)));
    drop(probe);

    let ready = Barrier::new(2);
    let legacy = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            ready.wait();
            allocate(&state.store(), |next| {
                let number = *next;
                *next += 1;
                number
            })
        });
        ready.wait();
        numbers.finish();
        writer.join().unwrap().unwrap()
    });
    assert_eq!(legacy, 2);
    assert_eq!(book.number("a", NodeId(42)), Some(1));
    assert_eq!(next_number(&store), 3);
    assert!(book.take_error().is_none());
}

#[test]
fn ref_book_can_allocate_when_the_lock_cannot_be_opened() {
    let state = State::new();
    fs::create_dir_all(state.0.join("refs-next.lock")).unwrap();
    let store = state.store();
    write_next_number(&store, 7).unwrap();
    let mut book = RefBook::open(store.clone(), "a");
    let mut numbers = book.numbering();
    assert_eq!(numbers.number(NodeId(42)), Some(7));
    numbers.finish();
    assert!(book.take_error().is_none());
    assert_eq!(next_number(&store), 8);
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
