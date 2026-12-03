#![allow(clippy::unwrap_used)]

use std::fs;

use tabref_core::contract::NodeId;
use tabref_core::{RefEntry, RefMap};

use super::super::RefBook;
use super::super::counter::{allocate, next_number};
use super::State;

fn legacy_map(count: u32) -> RefMap {
    let mut map = RefMap::new("TAB", "https://legacy.test/");
    for number in 1..=count {
        map.push(RefEntry {
            role: "button".into(),
            name: Some(format!("Button {number}")),
            token: format!("cdp:T:F:L:{number}"),
        });
    }
    map
}

#[test]
fn legacy_snapshot_refs_raise_the_corrupt_counter_recovery_floor() {
    let state = State::new();
    let store = state.store();
    store.save("s1111111", &legacy_map(2)).unwrap();
    store.write_state("refs-next", "4294967295").unwrap();
    let given = allocate(&store, |next| {
        let given = *next;
        *next += 1;
        given
    })
    .unwrap();
    assert_eq!(given, 3);
    assert_eq!(next_number(&store), 4);
}

#[test]
fn readable_v03_index_refs_raise_the_corrupt_counter_recovery_floor() {
    let state = State::new();
    let store = state.store();
    store
        .write_state("refs-v03-index", r#"{"missing":[2]}"#)
        .unwrap();
    store.write_state("refs-next", "4294967295").unwrap();
    let given = allocate(&store, |next| {
        let given = *next;
        *next += 1;
        given
    })
    .unwrap();
    assert_eq!(given, 3);
    assert_eq!(next_number(&store), 4);
}

#[test]
fn unreadable_legacy_refmaps_fail_closed_during_corrupt_counter_recovery() {
    for garbage in [false, true] {
        let state = State::new();
        let store = state.store();
        store.save("s1111111", &legacy_map(2)).unwrap();
        let refmap = state.0.join("snapshots/s1111111/refmap.json");
        if garbage {
            fs::write(&refmap, "not JSON").unwrap();
        } else {
            fs::remove_file(&refmap).unwrap();
        }
        store.write_state("refs-next", "4294967295").unwrap();
        let error = allocate(&store, |next| {
            let given = *next;
            *next += 1;
            given
        })
        .unwrap_err();
        assert_eq!(error.kind(), Some("ref_counter_exhausted"));
        assert_eq!(
            fs::read_to_string(state.0.join("refs-next")).unwrap(),
            "4294967295"
        );
        let mut book = RefBook::open(store.clone(), "a");
        let mut numbering = book.numbering();
        assert_eq!(numbering.number(NodeId(42)), None);
        numbering.finish();
        assert_eq!(
            book.take_error().unwrap().kind(),
            Some("ref_counter_exhausted")
        );
    }
}
