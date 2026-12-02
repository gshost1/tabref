use tabref_core::contract::{Block, BlockKind, Frames, apply, check_order};

use super::*;

fn block(id: u64, kind: BlockKind, items: Vec<Item>) -> Block {
    Block {
        id: NodeId(id),
        kind,
        items,
        key: None,
        label: None,
        stable: None,
        rows_below: None,
    }
}

fn text(id: u64, value: &str) -> Item {
    Item::Text {
        id: NodeId(id),
        text: value.to_owned(),
    }
}

fn model(items: Vec<Item>) -> PageModel {
    PageModel {
        tab: "test".into(),
        version: 0,
        url: "about:blank".into(),
        title: String::new(),
        body: block(1, BlockKind::Generic, items),
        dialogs: block(2, BlockKind::Dialogs, vec![]),
        ref_order: vec![],
        frames: Frames::default(),
        truncated: None,
    }
}

#[test]
fn evacuation_and_inserted_subtree_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let a = model(vec![Item::Block(block(
        3,
        BlockKind::Generic,
        vec![text(4, "old"), text(5, "gone")],
    ))]);
    let mut b = model(vec![Item::Block(block(
        6,
        BlockKind::Generic,
        vec![text(4, "new"), text(7, "added")],
    ))]);
    b.version = 1;
    let mut history = ModelHistory::new(EngineConfig::default());
    history.publish("doc", a.clone(), Coverage::default());
    let set = history
        .publish("doc", b.clone(), Coverage::default())
        .ok_or("missing change")?;
    check_order(&a, &b, &set)?;
    assert_eq!(apply(&a, &set)?, b);
    assert!(set.records.iter().any(|record| matches!(
        record, Change::Removed { item: Item::Block(block), .. } if block.items == [text(5, "gone")]
    )));
    Ok(())
}

#[test]
fn seeded_recorded_versions_round_trip_for_every_retained_range()
-> Result<(), Box<dyn std::error::Error>> {
    let config = EngineConfig {
        history_versions: 40,
        ..EngineConfig::default()
    };
    let mut history = ModelHistory::new(config);
    let mut current = model((3..12).map(|id| text(id, "initial")).collect());
    history.publish("doc", current.clone(), Coverage::default());
    let mut recorded = vec![serde_json::to_string(&current)?];
    let mut next_id = 12;
    let mut seed = 100u32;
    let mut draw = |n| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 16) as usize) % n
    };
    for _ in 0..32 {
        let n = current.body.items.len();
        match draw(4) {
            0 if n > 1 => {
                current.body.items.remove(draw(n));
            }
            1 if n > 1 => current.body.items.swap(draw(n), draw(n)),
            2 if n > 0 => {
                if let Item::Text { text, .. } = &mut current.body.items[draw(n)] {
                    text.push('!');
                }
            }
            _ => {
                current.body.items.insert(draw(n + 1), text(next_id, "new"));
                next_id += 1;
            }
        }
        if let Some(set) = history.publish("doc", current.clone(), Coverage::default()) {
            current.version = set.to;
            recorded.push(serde_json::to_string(&current)?);
        }
        for record in &recorded {
            let before: PageModel = serde_json::from_str(record)?;
            let Since::Changes(set) = history.changes_since(before.version) else {
                return Err("history unexpectedly dropped a version".into());
            };
            check_order(&before, &current, &set)?;
            assert_eq!(apply(&before, &set)?, current);
        }
    }
    Ok(())
}

#[test]
fn no_ops_navigation_churn_and_expiry() -> Result<(), Box<dyn std::error::Error>> {
    let config = EngineConfig {
        history_versions: 4,
        ..EngineConfig::default()
    };
    let mut history = ModelHistory::new(config);
    let mut current = model(vec![text(3, "one")]);
    assert!(
        history
            .publish("doc", current.clone(), Coverage::default())
            .is_none()
    );
    assert!(
        history
            .publish("doc", current.clone(), Coverage::default())
            .is_none()
    );
    for value in ["two", "three", "four"] {
        current.body.items = vec![text(3, value)];
        history
            .publish("doc", current.clone(), Coverage::default())
            .ok_or("missing change")?;
    }
    let Since::Changes(delta) = history.changes_since(2) else {
        return Err("missing version".into());
    };
    assert_eq!(delta.churn, [NodeId(3)]);
    assert_eq!(delta.to, 3);
    let navigation = history
        .publish("new", model(vec![]), Coverage::default())
        .ok_or("no navigation")?;
    assert!(navigation.navigated);
    assert_eq!(history.changes_since(99), Since::Gone);
    let Since::Changes(delta) = history.changes_since(1) else {
        return Err("missing earlier document".into());
    };
    assert!(delta.navigated);
    assert!(delta.records.is_empty());
    let expired = history
        .publish("new", model(vec![text(3, "five")]), Coverage::default())
        .ok_or("missing change")?;
    assert_eq!(expired.to, 5);
    assert_eq!(history.changes_since(0), Since::Gone);
    Ok(())
}

#[test]
fn unchecked_rotation_does_not_add_versions_or_churn() {
    let mut history = ModelHistory::new(EngineConfig::default());
    let model = model(vec![text(3, "unchanged")]);
    for unchecked in [10, 5, 10, 0] {
        history.set_unchecked_visibility(unchecked);
        assert!(
            history
                .publish("doc", model.clone(), Coverage::default())
                .is_none()
        );
        let Since::Changes(delta) = history.changes_since(model.version) else {
            panic!("unchanged version was discarded");
        };
        assert_eq!(delta.to, model.version);
        assert_eq!(delta.coverage.unchecked_elements, unchecked);
        assert!(delta.records.is_empty());
        assert!(delta.churn.is_empty());
    }
}

#[test]
fn record_cap_limits_only_the_net_change_set() {
    let mut history = ModelHistory::new(EngineConfig {
        record_cap: 2,
        ..EngineConfig::default()
    });
    let mut initial = model(vec![]);
    initial.version = 7 << 40;
    let start = initial.version;
    history.publish("doc", initial.clone(), Coverage::default());
    for count in [2, 3, 6] {
        history.publish(
            "doc",
            model((3..3 + count).map(|id| text(id, "added")).collect()),
            Coverage::default(),
        );
    }
    for from in [start, start + 1, start + 2] {
        assert!(matches!(history.changes_since(from),
            Since::Changes(set) if set.overflow && set.records.is_empty() && set.to == start + 3));
    }
    history.publish("doc", initial, Coverage::default());
    assert!(matches!(history.changes_since(start),
        Since::Changes(set) if !set.overflow && set.records.is_empty() && set.to == start + 4));
}

#[test]
fn history_includes_the_current_version_and_all_64_prior_versions() {
    let config = EngineConfig::default();
    assert_eq!(config.history_versions, 64);
    let mut history = ModelHistory::new(config);
    let mut initial = model(vec![]);
    initial.version = 7 << 40;
    let start = initial.version;
    history.publish("doc", initial, Coverage::default());
    for i in 1..=65 {
        history.publish(
            "doc",
            model(vec![text(3, &i.to_string())]),
            Coverage::default(),
        );
    }
    let current = start + 65;
    assert!(matches!(history.changes_since(current),
        Since::Changes(set) if !set.overflow && set.records.is_empty() && set.to == current));
    assert!(matches!(history.changes_since(current - 64),
        Since::Changes(set) if !set.overflow && !set.records.is_empty() && set.to == current));
    assert_eq!(history.changes_since(current - 65), Since::Gone);
    assert_eq!(history.changes_since(start - 1), Since::Gone);
    assert_eq!(history.changes_since(current + 1), Since::Gone);
    assert_eq!(history.changes_since(8 << 40), Since::Gone);
}
