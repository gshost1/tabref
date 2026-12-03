#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use tabref_core::contract::{Change, Item, NodeId, Since};
use tabref_core::{RefStore, new_snapshot_id};

use super::cap_tests::{button, look};
use super::*;

struct State(PathBuf);

impl State {
    fn new() -> Self {
        Self(std::env::temp_dir().join(new_snapshot_id()))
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
fn corrupt_counter_preview_numbers_do_not_collide_with_existing_refs() {
    let state = State::new();
    let store = state.store();
    let save_item = button(11, "Save");
    let new_item = button(12, "New");
    let Item::Control(save) = save_item.clone() else {
        unreachable!()
    };
    let Item::Control(new_control) = new_item.clone() else {
        unreachable!()
    };
    let mut persisted = RefBook::open(store.clone(), "tab");
    let mut numbers = persisted.numbering();
    assert_eq!(numbers.number(save.id), Some(1));
    numbers.finish();
    persisted.remember_control(&save, "tab");
    assert!(persisted.take_error().is_none());
    drop(persisted);
    store.write_state("refs-next", "4294967295").unwrap();

    let mut focused = save.clone();
    focused.states.push("focused".into());
    let records = vec![
        Change::States {
            id: save.id,
            added: vec!["focused".into()],
            removed: vec![],
        },
        Change::Added {
            parent: NodeId(1),
            after: Some(save.id),
            item: new_item,
        },
    ];
    let look = look(
        vec![Item::Control(focused), Item::Control(new_control)],
        records,
    );
    let mut before = look.model.clone();
    before.version = 1;
    before.body.items = vec![Item::Control(save.clone())];
    let Some(Since::Changes(changes)) = &look.since else {
        unreachable!()
    };
    let cursor = Cursor {
        version: changes.from,
        shown: Shown::default(),
    };
    let mut refs = RefBook::open(store, "tab");
    let update = render_delta(
        Delta {
            look: &look,
            since: None,
            before: Some(&before),
            cursor: Some(&cursor),
            receipt_target: None,
        },
        &mut refs,
    );
    assert_eq!(
        update.lines,
        ["~ [e1 button Save (focused)]", "+ [e2 button New]"]
    );
}
