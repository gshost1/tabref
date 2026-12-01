use std::collections::BTreeSet;

use tabref_core::contract::{ApplyErrorReason, Change};

use super::{Recording, directories, fixtures};

macro_rules! variants {
    ($key:ident, $all:ident, $kind:ident; $($variant:ident $(, $fields:tt)?;)+) => {
        const $all: &[&str] = &[$(stringify!($variant)),+];

        fn $key(value: &$kind) -> &'static str {
            match value {
                $($kind::$variant $($fields)? => stringify!($variant),)+
            }
        }
    };
}

variants!(change_name, CHANGES, Change;
    Added, { .. };
    Removed, { .. };
    Moved, { .. };
    Text, { .. };
    Value, { .. };
    States, { .. };
    Replaced, { .. };
    BlockMeta, { .. };
    Meta, { .. };
    Title, { .. };
    Url, { .. };
);

variants!(rejection_name, REJECTIONS, ApplyErrorReason;
    Navigated;
    Overflow;
    VersionMismatch, { .. };
    VersionRegressed, { .. };
    RecordsWithoutVersionAdvance;
    MetaNotLast;
    TitleOrUrlNotFirst;
    OutOfOrder, (_);
    DuplicateRecord, (_);
    DuplicateId, (_);
    AddedOutsideSubtree, (_);
    AddedNodeChanged, (_);
    MissingItem, (_);
    MissingBlock, (_);
    InvalidAnchor, (_);
    MoveIntoSelf, (_);
    ItemMismatch, (_);
    WrongItemKind, (_);
    InvalidDialogsKind, (_);
    InvalidDialogItem, (_);
    TextMismatch, (_);
    ValueMismatch, (_);
    StateAbsent, { .. };
    StateAlreadyPresent, { .. };
    InvalidStateOrder, (_);
    NestedRemoval, (_);
    TitleMismatch;
    UrlMismatch;
);

#[test]
fn fixtures_cover_every_change_and_rejection_variant() {
    let fixtures = fixtures();
    let mut changes = BTreeSet::new();
    let mut rejections = BTreeSet::new();
    for directory in directories(&fixtures.join("streams")) {
        let recording = Recording::read(&directory, false);
        for (_, set) in recording.sets {
            if set.navigated || set.overflow {
                continue;
            }
            changes.extend(set.records.iter().map(change_name));
        }
    }
    for directory in directories(&fixtures.join("rejects")) {
        let recording = Recording::read(&directory, true);
        rejections.insert(rejection_name(&recording.expectation(&directory).reason));
    }
    assert_covered("Change", CHANGES, &changes);
    assert_covered("ApplyErrorReason", REJECTIONS, &rejections);
}

fn assert_covered(kind: &str, required: &[&str], seen: &BTreeSet<&str>) {
    let missing: Vec<_> = required
        .iter()
        .filter(|name| !seen.contains(*name))
        .collect();
    assert!(
        missing.is_empty(),
        "{kind} variants without fixtures: {missing:?}"
    );
}
