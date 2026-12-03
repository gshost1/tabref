#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::sync::Barrier;

use tabref_core::contract::{Control, NodeId};

use super::super::counter::book::{read_book_state, tab_key};
use super::super::counter::next_number;
use super::super::{RefBook, RefError};
use super::{State, control, print};

fn node(thread: usize, round: usize, index: usize) -> NodeId {
    NodeId(((thread + 1) * 1_000_000 + round * 4 + index + 1) as u64)
}

#[test]
fn concurrent_allocations_and_saves_from_two_tabs_never_collide_or_lose_index_entries() {
    for thread_count in [2_usize, 4] {
        let state = State::new();
        let store = state.store();
        let barrier = Barrier::new(thread_count);
        std::thread::scope(|scope| {
            for thread in 0..thread_count {
                let store = store.clone();
                let barrier = &barrier;
                scope.spawn(move || {
                    let tab = format!("t{thread}");
                    let template = control(0);
                    for round in 0..5 {
                        barrier.wait();
                        let controls: Vec<_> = (0..4)
                            .map(|index| Control {
                                id: node(thread, round, index),
                                ..template.clone()
                            })
                            .collect();
                        print(&mut RefBook::open(store.clone(), &tab), &controls);
                    }
                });
            }
        });
        let checker = RefBook::open(store.clone(), "check");
        let total = thread_count * 20;
        let mut numbers = HashSet::new();
        for thread in 0..thread_count {
            let tab = format!("t{thread}");
            for round in 0..5 {
                for index in 0..4 {
                    let id = node(thread, round, index);
                    let number = checker.number(&tab, id).unwrap();
                    assert!(numbers.insert(number));
                    assert_eq!(checker.owner(&format!("e{number}")), Ok((tab.clone(), id)));
                }
            }
        }
        assert_eq!(numbers.len(), total);
        assert_eq!(numbers.iter().copied().min(), Some(1));
        assert_eq!(numbers.iter().copied().max(), Some(total as u32));
        assert_eq!(next_number(&store), total as u32 + 1);
        let index: BTreeMap<String, Vec<u32>> =
            read_book_state(&store, "refs-v03-index").unwrap().unwrap();
        for thread in 0..thread_count {
            assert_eq!(index[&format!("t{thread}")].len(), 20);
        }
    }
}

#[test]
fn concurrent_allocation_and_recovery_never_reuse_refs() {
    let state = State::new();
    let store = state.store();
    print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
    print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
    fs::remove_file(state.0.join("refs-next")).unwrap();
    fs::remove_file(state.0.join("refs-v03-index")).unwrap();
    let barrier = Barrier::new(2);
    let mut allocated: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = [("c", 46), ("d", 47)]
            .into_iter()
            .map(|(tab, id)| {
                let store = store.clone();
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    let mut book = RefBook::open(store, tab);
                    let mut numbers = book.numbering();
                    let number = numbers.number(NodeId(id)).unwrap();
                    numbers.finish();
                    book.remember_control(&control(id), tab);
                    assert!(book.take_error().is_none());
                    (tab, id, number)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect()
    });
    allocated.sort_by_key(|(_, _, number)| *number);
    assert_eq!(
        allocated
            .iter()
            .map(|(_, _, number)| *number)
            .collect::<Vec<_>>(),
        [3, 4]
    );
    assert_eq!(next_number(&store), 5);
    let checker = RefBook::open(store, "check");
    for (tab, id, number) in [("a", 42, 1), ("b", 43, 2)].into_iter().chain(allocated) {
        assert_eq!(
            checker.owner(&format!("e{number}")),
            Ok((tab.to_owned(), NodeId(id)))
        );
    }
}

#[test]
fn crash_after_counter_write_before_book_write_burns_refs_safely() {
    let state = State::new();
    let store = state.store();
    let mut book = RefBook::open(store.clone(), "a");
    let mut numbers = book.numbering();
    assert_eq!(numbers.number(NodeId(42)), Some(1));
    numbers.finish();
    assert_eq!(next_number(&store), 2);
    std::mem::forget(book);
    assert_eq!(
        RefBook::open(store.clone(), "a").resolve("a", "e1"),
        Err(RefError::StaleRef)
    );
    let mut b = RefBook::open(store.clone(), "b");
    print(&mut b, &[control(43)]);
    assert_eq!(b.number("b", NodeId(43)), Some(2));
    assert_eq!(next_number(&store), 3);
}

#[test]
fn crash_after_book_write_before_index_write_preserves_uniqueness_and_heals() {
    let state = State::new();
    let store = state.store();
    print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
    print(&mut RefBook::open(store.clone(), "b"), &[control(43)]);
    fs::remove_file(state.0.join("refs-v03-index")).unwrap();
    assert_eq!(
        RefBook::open(store.clone(), "b").resolve("b", "e2"),
        Ok(NodeId(43))
    );
    let mut c = RefBook::open(store.clone(), "c");
    print(&mut c, &[control(44)]);
    assert_eq!(c.number("c", NodeId(44)), Some(3));
    assert_eq!(
        RefBook::open(store, "c").owner("e2"),
        Ok(("b".to_owned(), NodeId(43)))
    );
}

#[test]
fn unwritable_counter_blocks_allocation_and_save_before_book_mutation() {
    let state = State::new();
    let store = state.store();
    print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
    fs::remove_file(state.0.join("refs-next")).unwrap();
    fs::create_dir(state.0.join("refs-next")).unwrap();
    let mut b = RefBook::open(store.clone(), "b");
    let mut numbers = b.numbering();
    assert_eq!(numbers.number(NodeId(43)), None);
    numbers.finish();
    assert!(b.take_error().is_some());
    assert!(!state.0.join(tab_key("b")).exists());
    let book_path = state.0.join(tab_key("a"));
    let before = fs::read(&book_path).unwrap();
    let mut renamed = control(42);
    renamed.name = "Updated name".to_owned();
    let mut a = RefBook::open(store, "a");
    a.remember_control(&renamed, "a");
    assert!(a.take_error().is_some());
    assert_eq!(fs::read(&book_path).unwrap(), before);
}
