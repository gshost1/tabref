#![allow(clippy::unwrap_used)]

use std::fs;

use super::*;
use crate::cli::five::note_step;
use crate::view::v03::reply::Shown;
use tabref_core::contract::NodeId;
use tabref_page::Word;

#[test]
fn explicit_caller_takes_precedence_over_the_controlling_terminal() {
    let queried = std::cell::Cell::new(false);
    for explicit in ["agent-1", ""] {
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
fn fitting_state_evicts_older_callers_then_the_least_recently_used_tab() {
    let store = store("fit");
    let caller = CallerId("current".into());
    let cursor = Cursor {
        version: 2,
        shown: Shown {
            ids: vec![NodeId(100); 120],
            cuts: vec![],
        },
    };
    for tab in ["old", "recent"] {
        assert!(
            store
                .commit_after_success(&caller, tab, None, cursor.clone())
                .unwrap()
        );
    }
    let state = store.read_for_tab(&caller, "old").unwrap();
    let input = vec![
        ("older".to_owned(), CallerState::default()),
        (caller.0.clone(), state),
    ];
    let bytes = fit_state(input, 800).unwrap();
    assert!(bytes.len() <= 800);
    let states: BTreeMap<String, CallerState> = serde_json::from_slice(&bytes).unwrap();
    assert!(!states.contains_key("older"));
    assert_eq!(
        states["current"].cursors.keys().collect::<Vec<_>>(),
        ["old"]
    );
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
fn caller_state_recovers_corrupt_or_oversize_files_and_evicts_by_access() {
    let store = store("bounded");
    create_private_dir(store.store.base_dir()).unwrap();
    let path = store.store.base_dir().join(STATE);
    let caller = |index: usize| CallerId(index.to_string());
    fs::write(&path, "{bad").unwrap();
    assert!(store.read(&caller(0)).unwrap().notes.is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"{}");
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX_STATE_BYTES + 1)
        .unwrap();
    assert!(store.read(&caller(0)).unwrap().notes.is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"{}");
    for index in 0..MAX_CALLERS {
        store
            .apply_note(&caller(index), NoteStep::Pin(index.to_string()))
            .unwrap()
            .unwrap();
    }
    assert_eq!(store.read(&caller(0)).unwrap().notes, ["0"]);
    store
        .apply_note(&caller(MAX_CALLERS), NoteStep::Clear)
        .unwrap()
        .unwrap();
    assert!(
        !store
            .read_all()
            .unwrap()
            .0
            .contains_key(&MAX_CALLERS.to_string())
    );
    store
        .apply_note(&caller(MAX_CALLERS), NoteStep::Pin("new".to_owned()))
        .unwrap()
        .unwrap();
    let (states, _) = store.read_all().unwrap();
    assert_eq!(states.len(), MAX_CALLERS);
    assert!(states.contains_key("0"));
    assert!(!states.contains_key("1"));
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
