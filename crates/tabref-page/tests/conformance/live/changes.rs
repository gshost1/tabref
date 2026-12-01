use tabref_core::contract::{Change, ChangeSet, Item, PageModel, Since, apply, check_order};

use super::harness::{Page, config, items, run};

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
        page.eval(
            "hit.setAttribute('role', 'textbox'); hit.setAttribute('aria-label', 'Custom control')",
        );
        for (index, edit) in [
            "text.firstChild.data = 'Edited text'",
            "nameControl.setAttribute('aria-label', 'New name')",
            "options.innerHTML = '<option>Refilled</option>'",
            "hit.setAttribute('role', 'button')",
            "region.setAttribute('aria-label', 'Renamed section')",
        ]
        .into_iter()
        .enumerate()
        {
            let before = page.look();
            page.eval(edit);
            let after = page.look();
            if let Some(set) = replay(page, &before, &after) {
                let item = items(&before.body)
                    .into_iter()
                    .find(|item| match (index, item) {
                        (0, Item::Text { text, .. }) => text == "Original text",
                        (1, Item::Control(control)) => control.name == "Original name",
                        (2, Item::Control(control)) => control.name == "Options",
                        (3, Item::Control(control)) => {
                            control.name == "Custom control" && !control.clickable
                        }
                        (4, Item::Block(block)) => {
                            block.label.as_deref() == Some("Original section")
                        }
                        _ => false,
                    })
                    .unwrap_or_else(|| panic!("missing original model item for {edit}"));
                let expected = item.id();
                assert!(
                    set.records.iter().any(|record| match (index, record) {
                        (0, Change::Text { id, new, .. }) =>
                            *id == expected && new == "Edited text",
                        (
                            1,
                            Change::Replaced {
                                id,
                                item: Item::Control(control),
                            },
                        ) => *id == expected && control.name == "New name",
                        (
                            2,
                            Change::Replaced {
                                id,
                                item: Item::Control(control),
                            },
                        ) =>
                            *id == expected
                                && control
                                    .options
                                    .iter()
                                    .any(|option| option.label == "Refilled"),
                        (
                            3,
                            Change::Replaced {
                                id,
                                item: Item::Control(control),
                            },
                        ) => *id == expected && control.clickable,
                        (4, Change::BlockMeta { id, label, .. }) =>
                            *id == expected && label.as_deref() == Some("Renamed section"),
                        _ => false,
                    }),
                    "{edit}: expected a record for {expected:?}; {set:?}"
                );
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

/// §4: An in-history range over the record cap overflows without returning records.
/// Legacy still returns Gone from changes_since (§4).
#[test]
fn c08_more_than_record_cap_overflows() {
    let config = tabref_core::contract::EngineConfig {
        record_cap: 5,
        ..config()
    };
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
            assert!(set.records.is_empty(), "{set:?}");
            assert_eq!(set.to, after.version);
        }
    });
}

/// §4: History includes the current version and the version history_versions steps back.
#[test]
fn c09_old_history_is_gone_and_prior_document_is_navigated() {
    let config = tabref_core::contract::EngineConfig {
        history_versions: 4,
        ..config()
    };
    let history = config.history_versions;
    run(&[("/", EDITS), ("/next", DOCUMENT)], config, |page| {
        page.look();
        page.eval("text.firstChild.data = 'Edit 0'");
        let oldest = page.look();
        for i in 1..=history {
            page.eval(&format!("text.firstChild.data = 'Edit {i}'"));
            page.look();
        }
        let before = page.look();
        let boundary = before.version - history as u64;
        assert_eq!(page.since(boundary - 1), Since::Gone);
        if let Some(set) = records(page, boundary) {
            assert_eq!(oldest.version, boundary);
            assert!(!set.overflow && !set.navigated, "{set:?}");
            assert_eq!(set.to, before.version);
            let id = items(&oldest.body)
                .into_iter()
                .find(|item| matches!(item, Item::Text { text, .. } if text == "Edit 0"))
                .unwrap()
                .id();
            assert_eq!(
                set.records,
                [Change::Text {
                    id,
                    old: "Edit 0".into(),
                    new: format!("Edit {history}"),
                }]
            );
        }
        if let Some(set) = records(page, before.version) {
            assert!(!set.overflow && !set.navigated, "{set:?}");
            assert_eq!(set.to, before.version);
            assert!(set.records.is_empty(), "{set:?}");
        }
        let next = format!("{}/next", before.url.trim_end_matches('/'));
        page.open(&next);
        let after = page.look();
        assert_eq!(after.url, next);
        if let Some(set) = records(page, before.version) {
            assert!(set.navigated && !set.overflow, "{set:?}");
            assert!(set.records.is_empty(), "{set:?}");
            assert_eq!(set.to, after.version);
        }
    });
}
