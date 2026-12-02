#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::fs::{self, File};

use tabref_core::RefStore;
use tabref_core::contract::NodeId;

use super::super::counter::book::{BOOK_IO, MAX_BOOK_BYTES, read_book_state, tab_key};
use super::super::counter::{allocate, next_number};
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
fn low_counter_rebuilds_from_books_and_never_reuses_other_tab_refs() {
    for remove_index in [false, true] {
        let state = State::new();
        let store = state.store();
        print(
            &mut RefBook::open(store.clone(), "b"),
            &[control(43), control(44), control(45)],
        );
        store.write_state("refs-next", "2").unwrap();
        if remove_index {
            fs::remove_file(state.0.join("refs-v03-index")).unwrap();
        }
        let mut c = RefBook::open(store.clone(), "c");
        print(&mut c, &[control(46)]);
        assert_eq!(c.number("c", NodeId(46)), Some(4));
        assert_eq!(
            RefBook::open(store.clone(), "b").resolve("b", "e2"),
            Ok(NodeId(44))
        );
        assert_eq!(
            RefBook::open(store.clone(), "d").owner("e2"),
            Ok(("b".to_owned(), NodeId(44)))
        );
        assert_eq!(next_number(&store), 5);
    }
}

#[test]
fn zero_counter_rebuilds_from_books_and_never_reuses_refs() {
    let state = State::new();
    let store = state.store();
    print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
    store.write_state("refs-next", "0").unwrap();
    let mut c = RefBook::open(store.clone(), "c");
    print(&mut c, &[control(46)]);
    assert_eq!(c.number("c", NodeId(46)), Some(2));
    assert_eq!(
        RefBook::open(store.clone(), "b").resolve("b", "e1"),
        Ok(NodeId(43))
    );
    assert_eq!(next_number(&store), 3);
}

#[test]
fn terminal_counter_is_a_fast_path_and_v03_allocation_fails_cleanly() {
    let state = State::new();
    let store = state.store();
    store.write_state("refs-next", "10000001").unwrap();
    store
        .write_state("refs-v03-index", r#"{"a":[10000000]}"#)
        .unwrap();
    store
        .write_state(
            &tab_key("a"),
            r#"{"next":10000001,"entries":[[10000000,[42,null]]]}"#,
        )
        .unwrap();
    let book_path = state.0.join(tab_key("a"));
    let before = fs::read(&book_path).unwrap();
    BOOK_IO.set((0, 0));
    let mut book = RefBook::open(store.clone(), "a");
    let mut numbering = book.numbering();
    assert_eq!(numbering.number(NodeId(43)), None);
    numbering.finish();
    assert!(book.take_error().is_none());
    assert_eq!(BOOK_IO.get(), (2, 0));
    assert_eq!(next_number(&store), 10_000_001);
    assert_eq!(fs::read(&book_path).unwrap(), before);
    assert_eq!(
        fs::read_to_string(state.0.join("refs-next")).unwrap(),
        "10000001"
    );
}

#[test]
fn low_book_next_does_not_erase_entries_or_lower_the_recovery_floor() {
    for legacy_array in [false, true] {
        let state = State::new();
        let store = state.store();
        store.write_state("refs-next", "2").unwrap();
        let entries = r#"[[1,[41,null]],[2,[42,null]],[3,[43,null]]]"#;
        let rows = if legacy_array {
            entries.to_owned()
        } else {
            format!(r#"{{"next":2,"entries":{entries}}}"#)
        };
        store.write_state(&tab_key("a"), &rows).unwrap();
        let mut a = RefBook::open(store.clone(), "a");
        assert_eq!(a.resolve("a", "e2"), Ok(NodeId(42)));
        assert_eq!(a.resolve("a", "e3"), Ok(NodeId(43)));
        print(&mut a, &[control(42)]);
        let persisted: serde_json::Value = read_book_state(&store, &tab_key("a")).unwrap().unwrap();
        assert_eq!(persisted["entries"].as_array().unwrap().len(), 3);
        if !legacy_array {
            assert_eq!(persisted["next"], serde_json::json!(4));
        }
        let mut c = RefBook::open(store.clone(), "c");
        print(&mut c, &[control(50)]);
        assert_eq!(c.number("c", NodeId(50)), Some(4));
        assert_eq!(next_number(&store), 5);
    }
}

#[test]
fn repairing_low_book_next_marks_the_book_dirty_without_entry_changes() {
    let state = State::new();
    let store = state.store();
    store.write_state("refs-next", "4").unwrap();
    store
        .write_state(
            &tab_key("a"),
            r#"{"next":2,"entries":[[1,[41,"[e1 button Save]"]],[2,[42,"[e2 button Save]"]],[3,[43,"[e3 button Save]"]]]}"#,
        )
        .unwrap();
    let mut a = RefBook::open(store.clone(), "a");
    print(&mut a, &[control(41), control(42), control(43)]);
    let persisted: serde_json::Value = read_book_state(&store, &tab_key("a")).unwrap().unwrap();
    assert_eq!(persisted["next"], serde_json::json!(4));
    assert_eq!(persisted["entries"].as_array().unwrap().len(), 3);
}

#[test]
fn huge_index_number_is_discarded_without_poisoning_counter() {
    for extra in ["4294967294", "500"] {
        let state = State::new();
        let store = state.store();
        print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
        store
            .write_state("refs-v03-index", &format!(r#"{{"a":[1],"x":[{extra}]}}"#))
            .unwrap();
        assert_eq!(
            RefBook::open(store.clone(), "b").owner("e1"),
            Ok(("a".to_owned(), NodeId(42)))
        );
        assert_eq!(next_number(&store), 2);
        let mut c = RefBook::open(store.clone(), "c");
        print(&mut c, &[control(50)]);
        assert_eq!(c.number("c", NodeId(50)), Some(2));
        assert_eq!(next_number(&store), 3);
        let index: serde_json::Value = read_book_state(&store, "refs-v03-index").unwrap().unwrap();
        assert_eq!(index, serde_json::json!({"a":[1],"c":[2]}));
    }
}

#[test]
fn huge_book_next_and_entries_never_poison_counter() {
    for entries in ["[]", "[[4294967294,[99,null]]]"] {
        let state = State::new();
        let store = state.store();
        print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
        store
            .write_state(
                &tab_key("z"),
                &format!(r#"{{"next":4294967295,"entries":{entries}}}"#),
            )
            .unwrap();
        fs::remove_file(state.0.join("refs-next")).unwrap();
        if entries != "[]" {
            assert_eq!(
                RefBook::open(store.clone(), "z").resolve("z", "e4294967294"),
                Err(RefError::StaleRef)
            );
        }
        let mut c = RefBook::open(store.clone(), "c");
        print(&mut c, &[control(50)]);
        assert_eq!(c.number("c", NodeId(50)), Some(2));
        assert_eq!(next_number(&store), 3);
    }
}

#[test]
fn counter_above_the_domain_cap_is_exhausted_and_never_reset() {
    for stored in ["10000002", "4294967295"] {
        let state = State::new();
        let store = state.store();
        print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
        store.write_state("refs-next", stored).unwrap();
        let mut c = RefBook::open(store.clone(), "c");
        let mut numbering = c.numbering();
        assert_eq!(numbering.number(NodeId(50)), None);
        numbering.finish();
        assert!(c.take_error().is_none());
        assert_eq!(next_number(&store), stored.parse::<u32>().unwrap());
        assert_eq!(
            fs::read_to_string(state.0.join("refs-next")).unwrap(),
            stored
        );
    }
}

#[test]
fn lost_index_rebuilds_all_tabs_on_save_and_allocation() {
    for rename_only in [false, true] {
        let state = State::new();
        let store = state.store();
        let mut shown = control(42);
        print(&mut RefBook::open(store.clone(), "a"), &[shown.clone()]);
        print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
        fs::remove_file(state.0.join("refs-v03-index")).unwrap();
        if rename_only {
            shown.name = "Updated name".to_owned();
            print(&mut RefBook::open(store.clone(), "a"), &[shown]);
        } else {
            print(
                &mut RefBook::open(store.clone(), "a"),
                &[shown, control(44)],
            );
        }
        let d = RefBook::open(store.clone(), "d");
        assert_eq!(d.owner("e2"), Ok(("b".to_owned(), NodeId(43))));
        assert_eq!(d.owner("e1"), Ok(("a".to_owned(), NodeId(42))));
        if !rename_only {
            let a = RefBook::open(store.clone(), "a");
            assert_eq!(a.resolve("a", "e2"), Err(RefError::RefOtherTab));
            assert_eq!(a.resolve("a", "e3"), Ok(NodeId(44)));
        }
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
        let book = RefBook::open(store, "d");
        assert_eq!(book.owner("e1"), Ok(("a".to_owned(), NodeId(42))));
        assert_eq!(book.owner("e2"), Ok(("b".to_owned(), NodeId(43))));
        assert_eq!(book.owner("e3"), Ok(("c".to_owned(), NodeId(44))));
    }
}

#[test]
fn legacy_allocate_recovers_from_low_or_corrupt_counter_with_v03_books() {
    for stored in ["0", "1"] {
        let state = State::new();
        let store = state.store();
        print(
            &mut RefBook::open(store.clone(), "a"),
            &[control(42), control(43)],
        );
        store.write_state("refs-next", stored).unwrap();
        let given = allocate(&store, |next| {
            let given = *next;
            *next += 1;
            given
        })
        .unwrap();
        assert_eq!(given, 3);
        assert_eq!(next_number(&store), 4);
    }
}

#[test]
fn preview_treats_a_counter_above_the_cap_as_exhausted() {
    let state = State::new();
    let store = state.store();
    store.write_state("refs-next", "4294967295").unwrap();
    let book = RefBook::open(store, "a");
    let mut preview = book.preview("a", HashMap::new());
    let mut numbering = preview.numbering();
    assert_eq!(numbering.number(NodeId(1)), None);
}
