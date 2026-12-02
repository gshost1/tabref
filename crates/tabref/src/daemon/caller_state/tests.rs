#![allow(clippy::unwrap_used)]

use std::fs;

use super::store::{CallerFile, MAX_CALLERS, MAX_STATE_BYTES, MAX_TABS, OLD_STATE};
use super::*;
use crate::cli::five::note_step;
use crate::view::v03::reply::Shown;
use tabref_core::contract::NodeId;
use tabref_core::{RefStore, create_private_dir};
use tabref_page::Word;

#[path = "cursor_age_tests.rs"]
mod cursor_age_tests;

#[test]
fn explicit_caller_takes_precedence_over_the_controlling_terminal() {
    let queried = std::cell::Cell::new(false);
    for explicit in ["agent-1", " agent-1 "] {
        assert_eq!(
            resolve_local_caller(Some(explicit.into()), || {
                queried.set(true);
                None
            }),
            CallerId(explicit.into())
        );
    }
    assert!(!queried.get());
}

#[test]
fn controlling_terminal_is_the_caller_without_an_override() {
    assert_eq!(
        resolve_local_caller(None, || Some("/dev/pts/7".into())),
        CallerId("tty=/dev/pts/7".into())
    );
}

#[test]
fn detached_processes_use_the_default_caller() {
    assert_eq!(
        resolve_local_caller(None, || None),
        CallerId("default".into())
    );
}

#[test]
fn empty_or_whitespace_overrides_fall_back_to_tty_or_default() {
    for blank in ["", " \t\n", "\u{2003}"] {
        assert_eq!(
            resolve_local_caller(Some(blank.into()), || Some("/dev/pts/7".into())),
            CallerId("tty=/dev/pts/7".into())
        );
        assert_eq!(
            resolve_local_caller(Some(blank.into()), || None),
            CallerId("default".into())
        );
    }
}

#[test]
fn a_caller_keeps_only_the_sixteen_most_recently_used_tabs() {
    let store = store("fit");
    let caller = CallerId("current".into());
    let cursor = Cursor {
        version: 2,
        shown: Shown {
            ids: vec![NodeId(100); 120],
            cuts: vec![],
        },
    };
    for tab in 0..MAX_TABS {
        assert!(
            store
                .commit_after_success(&caller, &tab.to_string(), None, cursor.clone())
                .unwrap()
        );
    }
    store.read_for_tab(&caller, "0").unwrap();
    assert!(
        store
            .commit_after_success(&caller, "new", None, cursor)
            .unwrap()
    );
    let state = store.read(&caller).unwrap();
    assert_eq!(state.cursors.len(), MAX_TABS);
    assert!(state.cursors.contains_key("0"));
    assert!(state.cursors.contains_key("new"));
    assert!(!state.cursors.contains_key("1"));
}

#[test]
fn clear_does_not_create_caller_state_and_pin_trims_oversized_notes() {
    let store = store("clear-missing");
    let caller = CallerId("new".into());
    assert_eq!(
        store
            .apply_note(&caller, NoteStep::Clear)
            .unwrap()
            .unwrap()
            .count,
        0
    );
    assert!(!store.store.base_dir().exists());
    let mut notes: Vec<_> = (0..6).map(|i| i.to_string()).collect();
    let receipt = NoteStep::Pin("6".into()).apply(&mut notes).unwrap();
    assert_eq!(receipt.dropped.as_deref(), Some("0"));
    assert_eq!(notes, ["2", "3", "4", "5", "6"]);
}

#[test]
fn caller_override_limit_counts_bytes_and_hashes_long_values() {
    let valid = "é".repeat(64);
    assert_eq!(limit_caller(valid.clone()), valid);
    let long = "é".repeat(65);
    let hash = limit_caller(long.clone());
    assert!(hash.starts_with("hash=") && hash.len() < 128);
    assert_eq!(hash, limit_caller(long));
    assert_ne!(hash, limit_caller("x".repeat(129)));
}

#[test]
fn note_step_grammar() {
    let parse = |arg| note_step(&[Word::bare("note"), arg]).unwrap().unwrap();
    assert_eq!(
        parse(Word::quoted("order 4411")),
        NoteStep::Pin("order 4411".into())
    );
    assert_eq!(
        parse(Word::quoted("--clear")),
        NoteStep::Pin("--clear".into())
    );
    assert_eq!(parse(Word::bare("--clear")), NoteStep::Clear);
    assert!(note_step(&[Word::bare("note")]).unwrap().is_err());
}

fn store(test: &str) -> CallerStore {
    let path = std::env::temp_dir().join(format!("tabref-callers-{}-{test}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    CallerStore::new(RefStore::new(path))
}

#[test]
fn a_new_callers_transaction_does_not_hold_the_directory_lock() {
    let store = store("parallel-transactions");
    let (entered, in_transaction) = std::sync::mpsc::channel();
    let (release, finish_transaction) = std::sync::mpsc::channel();
    let (completed, other_completed) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let store = &store;
        scope.spawn(move || {
            store
                .update(&CallerId("first".into()), |_| {
                    entered.send(()).unwrap();
                    finish_transaction.recv().unwrap();
                    ((), false)
                })
                .unwrap();
        });
        in_transaction.recv().unwrap();
        scope.spawn(move || {
            let result = store.apply_note(&CallerId("second".into()), NoteStep::Pin("note".into()));
            completed.send(result).unwrap();
        });
        let result = other_completed.recv_timeout(std::time::Duration::from_secs(5));
        release.send(()).unwrap();
        assert_eq!(result.unwrap().unwrap().unwrap().count, 1);
    });
}

#[test]
fn commits_move_only_the_successful_callers_tab() {
    let store = store("cursors");
    let ada = CallerId("ada".into());
    let jo = CallerId("jo".into());
    let first = Cursor {
        version: 1,
        shown: Shown {
            ids: vec![NodeId(19)],
            cuts: vec![],
        },
    };
    let next = Cursor {
        version: 2,
        shown: Shown {
            ids: vec![NodeId(23)],
            cuts: vec![],
        },
    };
    assert!(
        store
            .commit_after_success(&ada, "tab-a", None, first.clone())
            .unwrap()
    );
    assert!(
        store
            .commit_after_success(&ada, "tab-b", None, next.clone())
            .unwrap()
    );
    assert!(
        store
            .commit_after_success(&jo, "tab-a", None, next.clone())
            .unwrap()
    );
    assert!(
        !store
            .commit_after_success(&ada, "tab-a", None, next.clone())
            .unwrap()
    );
    let reopened = CallerStore::new(store.store.clone());
    assert_eq!(reopened.read(&ada).unwrap().cursors["tab-a"], first);
    assert_eq!(reopened.read(&ada).unwrap().cursors["tab-b"], next);
    assert_eq!(reopened.read(&jo).unwrap().cursors["tab-a"], next);
    assert!(
        reopened
            .commit_after_success(&ada, "tab-a", Some(&first), next.clone())
            .unwrap()
    );
    assert_eq!(store.read(&ada).unwrap().cursors["tab-a"], next);
}

#[test]
fn caller_state_recovers_corrupt_or_oversize_files() {
    let store = store("bounded");
    create_private_dir(&store.folder()).unwrap();
    let caller = CallerId("a".into());
    let path = store.path(&caller);
    fs::write(&path, "{bad").unwrap();
    assert!(store.read(&caller).unwrap().notes.is_empty());
    let repaired = fs::read(&path).unwrap();
    assert_eq!(
        serde_json::from_slice::<CallerFile>(&repaired)
            .unwrap()
            .caller,
        caller
    );
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX_STATE_BYTES + 1)
        .unwrap();
    assert!(store.read(&caller).unwrap().notes.is_empty());
    assert_eq!(fs::read(&path).unwrap(), repaired);
}

#[test]
fn legacy_map_is_discarded() {
    let store = store("old-map");
    create_private_dir(&store.folder()).unwrap();
    let legacy = store.store.base_dir().join(OLD_STATE);
    fs::write(&legacy, r#"{"default":{"notes":["old"]}}"#).unwrap();
    let caller = CallerId::resolved(None);
    assert!(store.read(&caller).unwrap().notes.is_empty());
    assert!(!legacy.exists());
}

#[test]
fn a_mismatched_caller_file_is_replaced_without_using_its_state() {
    let store = store("collision");
    create_private_dir(&store.folder()).unwrap();
    let caller = CallerId::resolved(None);
    let path = store.path(&caller);
    let bytes = serde_json::to_vec(&CallerFile {
        caller: CallerId("other".into()),
        state: CallerState {
            notes: vec!["other caller's note".into()],
            ..CallerState::default()
        },
    })
    .unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(store.read(&caller).unwrap().notes.is_empty());
    let repaired: CallerFile = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(repaired.caller, caller);
    assert!(repaired.state.notes.is_empty());
}

#[test]
fn an_oversized_cursor_drops_state_without_failing_the_commit() {
    let store = store("large-cursor");
    let caller = CallerId::resolved(None);
    let cursor = Cursor {
        version: 1,
        shown: Shown {
            ids: vec![NodeId(u64::MAX); (MAX_STATE_BYTES / 20) as usize + 1],
            cuts: vec![],
        },
    };
    assert!(serde_json::to_vec(&cursor).unwrap().len() as u64 > MAX_STATE_BYTES);
    store
        .apply_note(&caller, NoteStep::Pin("old".into()))
        .unwrap()
        .unwrap();
    assert!(
        store
            .commit_after_success(&caller, "tab", None, cursor)
            .unwrap()
    );
    let state = store.read_for_tab(&caller, "tab").unwrap();
    assert!(state.cursors.is_empty());
    assert!(state.notes.is_empty());
    assert!(fs::metadata(store.path(&caller)).unwrap().len() <= MAX_STATE_BYTES);
}

#[test]
fn a_new_caller_evicts_the_least_recently_written_file() {
    use std::time::{Duration, SystemTime};

    let store = store("caller-lru");
    let caller = |index: usize| CallerId(index.to_string());
    for index in 0..MAX_CALLERS {
        store
            .apply_note(&caller(index), NoteStep::Pin(index.to_string()))
            .unwrap()
            .unwrap();
    }
    for index in [0, 1] {
        let file = fs::File::options()
            .write(true)
            .open(store.path(&caller(index)))
            .unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(index as u64))
            .unwrap();
    }
    assert_eq!(store.read(&caller(0)).unwrap().notes, ["0"]);
    let old_lock = store.path(&caller(0)).with_extension("lock");
    assert!(old_lock.exists());
    store
        .apply_note(&caller(MAX_CALLERS), NoteStep::Clear)
        .unwrap()
        .unwrap();
    assert!(!store.path(&caller(MAX_CALLERS)).exists());
    store
        .apply_note(&caller(MAX_CALLERS), NoteStep::Pin("new".to_owned()))
        .unwrap()
        .unwrap();
    let caller_files = fs::read_dir(store.folder())
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "json")
        })
        .count();
    assert_eq!(caller_files, MAX_CALLERS);
    assert!(!store.path(&caller(0)).exists());
    assert!(!old_lock.exists());
    assert!(store.path(&caller(1)).exists());
}

#[test]
fn notes_persist_pin_evict_clear_and_refuse_overlong_text() {
    let store = store("notes");
    let caller = CallerId("ada".into());
    let full = "é".repeat(80);
    for text in [&full, "two", "three", "four", "five"] {
        assert!(
            store
                .apply_note(&caller, NoteStep::Pin(text.to_owned()))
                .unwrap()
                .is_ok()
        );
    }
    let reopened = CallerStore::new(store.store.clone());
    assert_eq!(
        reopened
            .apply_note(&caller, NoteStep::Pin("é".repeat(81)))
            .unwrap(),
        Err(NoteTooLong)
    );
    assert_eq!(reopened.read(&caller).unwrap().notes[0], full);
    assert_eq!(
        reopened
            .apply_note(&caller, NoteStep::Pin("six".into()))
            .unwrap()
            .unwrap(),
        NoteReceipt {
            count: 5,
            dropped: Some(full),
        }
    );
    assert_eq!(
        store.read(&caller).unwrap().notes,
        ["two", "three", "four", "five", "six"]
    );
    assert_eq!(
        reopened
            .apply_note(&caller, NoteStep::Clear)
            .unwrap()
            .unwrap()
            .count,
        0
    );
    assert!(store.read(&caller).unwrap().notes.is_empty());
}
