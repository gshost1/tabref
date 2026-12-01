use tabref_core::contract::{Control, Item, PageModel};

use super::harness::{config, items, run};
use crate::common::deadline;

const HTML: &str = include_str!("identity.html");

fn controls<'a>(model: &'a PageModel, name: &str) -> Vec<&'a Control> {
    items(&model.body)
        .into_iter()
        .filter_map(|item| match item {
            Item::Control(control) if control.name == name => Some(control),
            _ => None,
        })
        .collect()
}

/// §10.4: Legacy hashes the reinserted element to the same ID.
#[test]
fn c10_node_ids_survive_moves_but_not_reinsertion_or_navigation() {
    run(&[("/", HTML), ("/next", HTML)], config(), |page| {
        let initial = page.look();
        let id = controls(&initial, "Track me")[0].id;
        page.eval(
            "document.getElementById('destination').append(document.querySelector('#tracked'))",
        );
        assert_eq!(controls(&page.look(), "Track me")[0].id, id, "moved node");
        page.eval("window.detached = document.querySelector('#tracked'); detached.remove()");
        assert!(controls(&page.look(), "Track me").is_empty());
        page.eval("document.querySelector('#destination').append(detached)");
        let reinserted = controls(&page.look(), "Track me")[0].id;
        let next = format!("{}/next", initial.url.trim_end_matches('/'));
        page.engine.open(&next, false, deadline()).unwrap();
        let replaced = controls(&page.look(), "Track me")[0].id;
        assert_ne!(replaced, id, "id after document replacement");
        assert_ne!(replaced, reinserted, "id after document replacement");
        if page.legacy {
            assert_eq!(
                reinserted, id,
                "Legacy token hash is unchanged on reinsertion"
            );
        } else {
            assert_ne!(
                reinserted, id,
                "removed element reinserted after an intervening look"
            );
        }
    });
}

#[test]
fn c11_stable_key_survives_reload_and_identical_rows_are_ambiguous() {
    run(&[("/", HTML)], config(), |page| {
        let before = page.look();
        let key = &controls(&before, "Track me")[0].stable;
        assert!(key.key.starts_with("sk1:"));
        page.engine.open(&before.url, false, deadline()).unwrap();
        let after = page.look();
        assert_eq!(&controls(&after, "Track me")[0].stable, key);
        let rows = controls(&after, "Identical row action");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].stable.key, rows[1].stable.key);
        assert!(
            rows.iter().all(|control| control.stable.ambiguous),
            "{rows:?}"
        );
    });
}

#[test]
fn c12_hidden_text_is_searchable_but_absent_from_model() {
    run(&[("/", HTML)], config(), |page| {
        const TEXT: &str = "Hidden conformance phrase";
        let model = page.look();
        assert!(!serde_json::to_string(&model).unwrap().contains(TEXT));
        let hits = page
            .engine
            .search(&page.tab, TEXT, None, deadline())
            .unwrap();
        assert!(
            hits.iter().any(|hit| hit.hidden && hit.line.contains(TEXT)),
            "{hits:?}"
        );
    });
}
