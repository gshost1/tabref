use tabref_core::contract::{Change, ChangeSet, PageModel, Since, apply, check_order};

use super::harness::{Page, config, run};
use crate::common::deadline;

const EDITS: &str = include_str!("edits.html");
const DOCUMENT: &str = "<!doctype html><title>Next</title><p>Different document</p>";

/// §4: Legacy does not retain replay history.
fn records(page: &mut Page<'_>, version: u64) -> Option<ChangeSet> {
    if page.legacy {
        page.legacy_gone(version);
        return None;
    }
    let actual = page.since(version);
    let Since::Changes(set) = actual else {
        panic!("expected recorded changes from {version}, got {actual:?}");
    };
    assert_eq!(set.from, version);
    Some(set)
}

fn replay(page: &mut Page<'_>, before: &PageModel, after: &PageModel) -> Option<ChangeSet> {
    let set = records(page, before.version)?;
    assert!(!set.overflow && !set.navigated, "{set:?}");
    assert_eq!(set.to, after.version);
    assert_eq!(apply(before, &set).as_ref(), Ok(after));
    assert_eq!(check_order(before, after, &set), Ok(()));
    Some(set)
}

#[test]
fn c04_text_attributes_options_clickability_and_labels_replay() {
    run(&[("/", EDITS)], config(), |page| {
        for edit in [
            "text.firstChild.data = 'Edited text'",
            "nameControl.setAttribute('aria-label', 'New name')",
            "options.innerHTML = '<option>Refilled</option>'",
            "hit.addEventListener('click', () => {})",
            "region.setAttribute('aria-label', 'Renamed section')",
        ] {
            let before = page.look();
            page.eval(edit);
            let after = page.look();
            if let Some(set) = replay(page, &before, &after) {
                assert!(!set.records.is_empty(), "{edit}: {set:?}");
            }
        }
    });
}

#[test]
fn c05_add_remove_and_move_subtrees_replay() {
    run(&[("/", EDITS)], config(), |page| {
        let before = page.look();
        page.eval(
            "list.prepend(third); second.remove(); list.insertAdjacentHTML('afterbegin', '<li><button>New first</button></li>'); list.insertAdjacentHTML('beforeend', '<li><button>New last</button></li>');",
        );
        let after = page.look();
        if let Some(set) = replay(page, &before, &after) {
            assert!(
                set.records
                    .iter()
                    .any(|r| matches!(r, Change::Added { .. }))
            );
            assert!(
                set.records
                    .iter()
                    .any(|r| matches!(r, Change::Removed { .. }))
            );
            assert!(
                set.records
                    .iter()
                    .any(|r| matches!(r, Change::Moved { .. }))
            );
        }
    });
}

#[test]
fn c06_dialog_open_and_close_replay() {
    run(&[("/", EDITS)], config(), |page| {
        let before = page.look();
        assert!(before.dialogs.items.is_empty());
        page.eval("modal.showModal()");
        let opened = page.look();
        assert_eq!(opened.dialogs.items.len(), 1);
        if let Some(set) = replay(page, &before, &opened) {
            assert!(set.records.iter().any(
                |r| matches!(r, Change::Added { parent, .. } if *parent == before.dialogs.id)
            ));
        }
        page.eval("modal.close()");
        let closed = page.look();
        assert!(closed.dialogs.items.is_empty());
        if let Some(set) = replay(page, &opened, &closed) {
            let id = opened.dialogs.items[0].id();
            assert!(
                set.records
                    .iter()
                    .any(|r| matches!(r, Change::Removed { id: removed, .. } if *removed == id))
            );
        }
    });
}

/// §10.4: Every Legacy look increments the version, even without a change.
#[test]
fn c07_noop_mutation_keeps_version() {
    run(&[("/", EDITS)], config(), |page| {
        let before = page.look();
        page.eval("text.firstChild.data = text.firstChild.data");
        let after = page.look();
        if let Some(set) = replay(page, &before, &after) {
            assert!(set.records.is_empty(), "{set:?}");
        }
        if page.legacy {
            assert!(after.version > before.version, "same text written back");
            assert!(page.look().version > after.version, "unchanged page");
        } else {
            assert_eq!(before.version, after.version, "same text written back");
        }
    });
}

#[test]
fn c08_more_than_record_cap_overflows() {
    let config = config();
    let cap = config.record_cap;
    run(&[("/", EDITS)], config, |page| {
        let before = page.look();
        page.eval(&format!(
            "Array.from(document.querySelectorAll('#overflow p')).slice(0, {}).forEach((p, i) => p.firstChild.data = 'Changed ' + i)",
            cap + 1
        ));
        let after = page.look();
        if let Some(set) = records(page, before.version) {
            assert!(set.overflow && !set.navigated, "{set:?}");
            assert_eq!(set.to, after.version);
        }
    });
}

#[test]
fn c09_old_history_is_gone_and_prior_document_is_navigated() {
    let config = config();
    let cap = config.history_versions;
    run(&[("/", EDITS), ("/next", DOCUMENT)], config, |page| {
        let first = page.look();
        for i in 0..=cap {
            page.eval(&format!("text.firstChild.data = 'Edit {i}'"));
            page.look();
        }
        assert_eq!(page.since(first.version), Since::Gone);
        let before = page.look();
        let next = format!("{}/next", before.url.trim_end_matches('/'));
        page.engine.open(&next, false, deadline()).unwrap();
        let after = page.look();
        assert_eq!(after.url, next);
        if let Some(set) = records(page, before.version) {
            assert!(set.navigated && !set.overflow, "{set:?}");
            assert!(set.records.is_empty(), "{set:?}");
            assert_eq!(set.to, after.version);
        }
    });
}
