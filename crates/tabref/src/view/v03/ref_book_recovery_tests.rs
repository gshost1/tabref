#![allow(clippy::unwrap_used)]

use std::fs::{self, File};

use tabref_core::RefStore;
use tabref_core::contract::NodeId;

use super::super::counter::book::{MAX_BOOK_BYTES, tab_key};
use super::super::counter::next_number;
use super::super::{RefBook, RefError};
use super::{State, control, print};

fn damage(store: &RefStore, key: &str, oversized: bool) {
    if oversized {
        File::create(store.base_dir().join(key))
            .unwrap()
            .set_len(MAX_BOOK_BYTES + 1)
            .unwrap();
    } else {
        store.write_state(key, "not JSON").unwrap();
    }
}

#[test]
fn garbage_and_oversized_books_recover_without_reusing_refs() {
    for oversized in [false, true] {
        let state = State::new();
        let store = state.store();
        print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
        damage(&store, &tab_key("a"), oversized);
        let mut book = RefBook::open(store.clone(), "a");
        assert_eq!(book.resolve("a", "e1"), Err(RefError::StaleRef));
        print(&mut book, &[control(42)]);
        let book = RefBook::open(store, "a");
        assert_eq!(book.resolve("a", "e2"), Ok(NodeId(42)));
        assert_eq!(book.resolve("a", "e1"), Err(RefError::StaleRef));
    }
}

#[test]
fn garbage_and_oversized_indices_recover_on_the_next_book_save() {
    for oversized in [false, true] {
        let state = State::new();
        let store = state.store();
        let mut old = control(42);
        print(&mut RefBook::open(store.clone(), "a"), &[old.clone()]);
        damage(&store, "refs-v03-index", oversized);
        assert_eq!(
            RefBook::open(store.clone(), "b").owner("e1"),
            Err(RefError::StaleRef)
        );
        old.name = "Updated name".to_owned();
        print(&mut RefBook::open(store.clone(), "a"), &[old]);
        assert_eq!(
            RefBook::open(store, "b").owner("e1"),
            Ok(("a".to_owned(), NodeId(42)))
        );
    }
}

#[test]
fn saving_a_changed_book_repairs_the_counter_its_index_needs() {
    for oversized in [false, true] {
        let state = State::new();
        let store = state.store();
        let mut shown = control(42);
        print(&mut RefBook::open(store.clone(), "a"), &[shown.clone()]);
        damage(&store, "refs-v03-index", oversized);
        fs::remove_file(state.0.join("refs-next")).unwrap();
        shown.name = "Updated name".to_owned();
        print(&mut RefBook::open(store.clone(), "a"), &[shown]);
        assert_eq!(
            RefBook::open(store, "b").owner("e1"),
            Ok(("a".to_owned(), NodeId(42)))
        );
    }
}

#[test]
fn saving_one_tab_does_not_drop_another_tabs_index_entries_after_counter_loss() {
    let state = State::new();
    let store = state.store();
    let mut shown = control(42);
    print(&mut RefBook::open(store.clone(), "a"), &[shown.clone()]);
    print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
    fs::remove_file(state.0.join("refs-next")).unwrap();
    shown.name = "Updated name".to_owned();
    print(&mut RefBook::open(store.clone(), "a"), &[shown]);
    assert_eq!(
        RefBook::open(store, "c").owner("e2"),
        Ok(("b".to_owned(), NodeId(43)))
    );
}

#[test]
fn saving_without_an_index_restores_the_counter_from_all_books() {
    let state = State::new();
    let store = state.store();
    let mut shown = control(42);
    print(&mut RefBook::open(store.clone(), "a"), &[shown.clone()]);
    print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
    fs::remove_file(state.0.join("refs-next")).unwrap();
    fs::remove_file(state.0.join("refs-v03-index")).unwrap();
    shown.name = "Updated name".to_owned();
    print(&mut RefBook::open(store.clone(), "a"), &[shown]);
    assert_eq!(next_number(&store), 3);
    print(&mut RefBook::open(store.clone(), "c"), &[control(44)]);
    assert_eq!(RefBook::open(store, "c").resolve("c", "e3"), Ok(NodeId(44)));
}

#[test]
fn fresh_allocation_after_counter_loss_never_reuses_book_refs() {
    for remove_index in [false, true] {
        let state = State::new();
        let store = state.store();
        print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
        print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
        fs::remove_file(state.0.join("refs-next")).unwrap();
        if remove_index {
            fs::remove_file(state.0.join("refs-v03-index")).unwrap();
        }
        print(&mut RefBook::open(store.clone(), "c"), &[control(44)]);
        assert_eq!(next_number(&store), 4);
        let book = RefBook::open(store.clone(), "c");
        assert_eq!(book.resolve("c", "e3"), Ok(NodeId(44)));
        if !remove_index {
            let book = RefBook::open(store, "d");
            assert_eq!(book.owner("e1"), Ok(("a".to_owned(), NodeId(42))));
            assert_eq!(book.owner("e2"), Ok(("b".to_owned(), NodeId(43))));
            assert_eq!(book.owner("e3"), Ok(("c".to_owned(), NodeId(44))));
        }
    }
}
