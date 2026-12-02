#![allow(clippy::unwrap_used)]

use std::fs::{self, File, OpenOptions, TryLockError};
use std::path::PathBuf;
use std::sync::Barrier;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tabref_core::RefStore;
use tabref_core::contract::{Control, Item, NodeId, PageModel};

use super::counter::book::{BOOK_IO, MAX_BOOK_BYTES, read_book_state, tab_key};
use super::counter::{allocate, next_number, write_next_number};
use super::{RefBook, RefError, ViewOptions, render_view};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
struct State(PathBuf);

impl State {
    fn new() -> Self {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("tabref-v03-{}-{suffix}-{n}", std::process::id())))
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
fn reopening_an_unchanged_book_does_not_open_the_counter_or_its_lock() {
    let state = State::new();
    let store = state.store();
    let shown = control(42);
    print(
        &mut RefBook::open(store.clone(), "a"),
        std::slice::from_ref(&shown),
    );
    fs::remove_file(state.0.join("refs-next")).unwrap();
    fs::remove_file(state.0.join("refs-next.lock")).unwrap();
    let mut book = RefBook::open(store, "a");
    let mut numbering = book.numbering();
    assert_eq!(numbering.number(shown.id), Some(1));
    numbering.finish();
    book.remember_control(&shown, "a");
    assert!(book.take_error().is_none());
    assert!(!state.0.join("refs-next").exists());
    assert!(!state.0.join("refs-next.lock").exists());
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

fn control(id: u64) -> Control {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["before"].clone()).unwrap();
    let Item::Control(mut control) = model.body.items.into_iter().next().unwrap() else {
        unreachable!()
    };
    control.id = NodeId(id);
    control
}

fn print(book: &mut RefBook, controls: &[Control]) {
    let mut numbers = book.numbering();
    for control in controls {
        assert!(numbers.number(control.id).is_some());
    }
    numbers.finish();
    for control in controls {
        book.remember_control(control, book.tab());
    }
    assert!(book.take_error().is_none());
}

#[test]
fn storage_io_has_the_same_bound_for_one_or_many_printed_controls() {
    for count in [1, 300] {
        let state = State::new();
        let store = state.store();
        let template = control(0);
        let controls: Vec<_> = (1..=count)
            .map(|id| Control {
                id: NodeId(id),
                ..template.clone()
            })
            .collect();
        BOOK_IO.set((0, 0));
        print(&mut RefBook::open(store.clone(), "a"), &controls);
        assert_eq!(BOOK_IO.get(), (2, 2));
        let mut book = RefBook::open(store, "a");
        BOOK_IO.set((0, 0));
        print(&mut book, &controls);
        for id in 1..=count {
            assert_eq!(
                book.owner(&format!("e{id}")),
                Ok(("a".to_owned(), NodeId(id)))
            );
            assert!(book.retired_token(&format!("e{id}")).is_some());
        }
        assert_eq!(BOOK_IO.get(), (1, 0));
    }
}

#[test]
fn cap_evicts_the_least_recently_printed_ref_without_reusing_its_number() {
    let state = State::new();
    let store = state.store();
    let template = control(1);
    let controls: Vec<_> = (1..=5_000)
        .map(|id| Control {
            id: NodeId(id),
            ..template.clone()
        })
        .collect();
    print(&mut RefBook::open(store.clone(), "a"), &controls);
    let mut book = RefBook::open(store.clone(), "a");
    print(&mut book, &[template, control(5_001)]);
    let mut book = RefBook::open(store.clone(), "b");
    assert_eq!(book.resolve("a", "e1"), Ok(NodeId(1)));
    assert_eq!(book.resolve("a", "e2"), Err(RefError::StaleRef));
    assert_eq!(book.resolve("a", "e5001"), Ok(NodeId(5_001)));
    assert_eq!(book.retired_token("e2"), None);
    assert_eq!(book.number("a", NodeId(2)), None);
    book.select_tab("a");
    print(&mut book, &[control(2)]);
    assert_eq!(book.resolve("a", "e5002"), Ok(NodeId(2)));
    assert_eq!(book.resolve("a", "e3"), Err(RefError::StaleRef));
    let rows: serde_json::Value = read_book_state(&store, "refs-v03-book-61")
        .unwrap()
        .unwrap();
    assert_eq!(rows["entries"].as_array().unwrap().len(), 5_000);
}

#[test]
fn old_ref_files_are_ignored_without_resetting_the_session_counter() {
    let state = State::new();
    let store = state.store();
    for (key, value) in [
        ("refs-v03-owner-1", "42\na"),
        ("refs-v03-tab-61-42", "1"),
        ("refs-v03-identity-1", "[e1 button Old]"),
    ] {
        store.write_state(key, value).unwrap();
    }
    write_next_number(&store, 2).unwrap();
    let mut book = RefBook::open(store, "a");
    assert_eq!(book.resolve("a", "e1"), Err(RefError::StaleRef));
    assert_eq!(book.retired_token("e1"), None);
    assert_eq!(book.number("a", NodeId(42)), None);
    print(&mut book, &[control(42)]);
    assert_eq!(book.resolve("a", "e2"), Ok(NodeId(42)));

    let fresh_state = State::new();
    let mut fresh = RefBook::open(fresh_state.store(), "a");
    print(&mut fresh, &[control(42)]);
    assert_eq!(fresh.resolve("a", "e1"), Ok(NodeId(42)));
}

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
fn malformed_entries_and_duplicate_numbers_past_the_cap_are_discarded() {
    let state = State::new();
    let store = state.store();
    write_next_number(&store, 6_003).unwrap();
    let mut rows: Vec<_> = (1_u32..=6_001)
        .map(|n| (i128::from(n), (NodeId(u64::from(n)), None::<String>)))
        .collect();
    rows.extend([
        (6_001, (NodeId(77_000), None)),
        (6_002, (NodeId(6_001), None)),
        (0, (NodeId(77_001), None)),
        (6_003, (NodeId(77_002), None)),
        (i128::from(u32::MAX), (NodeId(77_003), None)),
        (i128::from(u32::MAX) + 1, (NodeId(77_004), None)),
        (-1, (NodeId(77_005), None)),
    ]);
    store
        .write_state(&tab_key("a"), &serde_json::to_string(&rows).unwrap())
        .unwrap();
    let mut book = RefBook::open(store.clone(), "a");
    print(&mut book, &[control(77_000)]);
    let book = RefBook::open(store.clone(), "a");
    assert_eq!(book.resolve("a", "e6001"), Ok(NodeId(6_001)));
    assert_eq!(book.resolve("a", "e6003"), Ok(NodeId(77_000)));
    for reference in ["e1", "e6002", "e4294967295"] {
        assert_eq!(book.resolve("a", reference), Err(RefError::StaleRef));
    }
    let persisted: serde_json::Value = read_book_state(&store, &tab_key("a")).unwrap().unwrap();
    assert_eq!(persisted["entries"].as_array().unwrap().len(), 5_000);
}

#[test]
fn dirty_index_is_sanitized_and_missing_books_are_pruned() {
    let state = State::new();
    let store = state.store();
    print(&mut RefBook::open(store.clone(), "a"), &[control(42)]);
    store
        .write_state(
            "refs-v03-index",
            r#"{"a":[1,1,0,-1,4294967295,4294967296],"missing":[2,2]}"#,
        )
        .unwrap();
    print(&mut RefBook::open(store.clone(), "b"), &[control(44)]);
    let index: serde_json::Value = read_book_state(&store, "refs-v03-index").unwrap().unwrap();
    assert_eq!(index, serde_json::json!({"a":[1],"b":[2]}));
    assert_eq!(
        RefBook::open(store, "b").resolve("b", "e1"),
        Err(RefError::RefOtherTab)
    );
}

#[test]
fn recording_a_print_without_numbering_acquires_the_tab_lock() {
    let state = State::new();
    let store = state.store();
    let mut shown = control(42);
    print(&mut RefBook::open(store.clone(), "a"), &[shown.clone()]);
    let mut book = RefBook::open(store.clone(), "a");
    shown.name = "Updated name".to_owned();
    book.remember_control(&shown, "a");
    assert!(book.take_error().is_none());
    assert_eq!(
        RefBook::open(store, "a").retired_token("e1").as_deref(),
        Some("[e1 button Updated name]")
    );
}
