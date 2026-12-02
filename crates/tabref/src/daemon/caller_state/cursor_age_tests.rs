use std::collections::HashMap;

use tabref_core::contract::{Look, Since};

use super::*;
use crate::view::v03::RefBook;
use crate::view::v03::reply::{Delta, render_delta};

fn fixture() -> (Look, Cursor) {
    let mut json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/golden/0.3/reply/a8-reorder.json"
    ))
    .unwrap();
    (
        serde_json::from_value(json["look"].take()).unwrap(),
        serde_json::from_value(json["session"]["cursor"].take()).unwrap(),
    )
}

fn update(look: &Look, state: &CallerState) -> String {
    let tab = &look.model.tab;
    let mut refs = RefBook::memory(tab, 1, HashMap::new());
    let delta = Delta {
        look,
        since: None,
        before: None,
        cursor: state.cursors.get(tab),
        receipt_target: None,
    };
    render_delta(delta, &mut refs).lines.join("\n")
}

#[test]
fn idle_cursors_yield_first_look_but_recent_use_refreshes_only_that_tab() {
    let store = store("cursor-age");
    let caller = CallerId::resolved(None);
    let (look, cursor) = fixture();
    let first_tab = look.model.tab.as_str();
    let at = |minutes: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(minutes * 60);
    for tab in [first_tab, "idle-tab"] {
        assert!(
            store
                .commit_after_success_at(&caller, tab, (None, cursor.clone()), || at(0))
                .unwrap()
        );
    }

    let recent = store.read_for_tab_at(&caller, first_tab, || at(9)).unwrap();
    assert!(update(&look, &recent).contains("reordered: 2 of 3 items moved"));
    let idle = store
        .read_for_tab_at(&caller, "idle-tab", || at(11))
        .unwrap();
    assert!(idle.cursors.contains_key(first_tab));
    let mut other = look.clone();
    other.model.tab = "idle-tab".into();
    assert!(update(&other, &idle).starts_with("first look: full view\n"));

    let refreshed = store
        .read_for_tab_at(&caller, first_tab, || at(19))
        .unwrap();
    assert!(update(&look, &refreshed).contains("reordered: 2 of 3 items moved"));
}

#[test]
fn recent_cursors_still_get_full_views_on_tab_and_document_mismatches() {
    let store = store("cursor-mismatch");
    let caller = CallerId::resolved(None);
    let (mut look, cursor) = fixture();
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(60);
    assert!(
        store
            .commit_after_success_at(&caller, &look.model.tab, (None, cursor), || at)
            .unwrap()
    );
    let state = store
        .read_for_tab_at(&caller, &look.model.tab, || at)
        .unwrap();
    let mut other = look.clone();
    other.model.tab = "other-tab".into();
    assert!(update(&other, &state).starts_with("first look: full view\n"));

    look.since = Some(Since::Gone);
    assert!(update(&look, &state).starts_with("page changed: full view\n"));
}

#[test]
fn same_tab_looks_only_touch_mtime_and_expiry_remains_per_tab() {
    let store = store("cursor-age-mtime");
    let caller = CallerId::resolved(None);
    let (look, cursor) = fixture();
    let a = look.model.tab.as_str();
    let b = "idle-tab";
    let at = |seconds: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + seconds);
    let path = store.path(&caller);
    assert!(
        store
            .commit_after_success_at(&caller, a, (None, cursor.clone()), || at(0))
            .unwrap()
    );
    let content = std::fs::read(&path).unwrap();
    store.read_for_tab_at(&caller, a, || at(30)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), content);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        at(30)
    );
    assert!(
        store
            .commit_after_success_at(&caller, b, (None, cursor), || at(40))
            .unwrap()
    );

    let recent = store.read_for_tab_at(&caller, a, || at(30 + 599)).unwrap();
    assert!(update(&look, &recent).contains("reordered: 2 of 3 items moved"));
    let idle = store.read_for_tab_at(&caller, b, || at(40 + 601)).unwrap();
    let mut other = look.clone();
    other.model.tab = b.into();
    assert!(update(&other, &idle).starts_with("first look: full view\n"));
    other.model.tab = a.into();
    other.since = Some(Since::Gone);
    assert!(update(&other, &idle).starts_with("page changed: full view\n"));
}
