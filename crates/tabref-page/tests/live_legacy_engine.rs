#![allow(clippy::unwrap_used)]

mod common;

use tabref_cdp::navigate;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{Action, Delivery, Engine, EngineConfig, Locator, RefusalCode, Target};
use tabref_page::LegacyEngine;

use common::{connect_to, deadline, launch, live, open_tab, serve};

const FORM: &str = r#"<!doctype html><title>Form</title>
<label>Name <input id="name"></label>
<label>Country <select><option>Norway</option><option value="se">Sweden</option></select></label>
<button onclick="document.querySelector('p').textContent='Saved'">Save</button>
<button disabled>Delete</button>
<p>Draft</p>"#;

#[test]
fn selects_clicks_and_fills_with_stable_document_ids() {
    if !live() {
        return;
    }
    let port = serve(&[("/", FORM), ("/next", FORM)]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default());
    let first = engine.look(tab, None, None, deadline()).unwrap();
    let name = first
        .model
        .ref_order
        .iter()
        .find(|node| node.name.as_deref() == Some("Name"))
        .unwrap()
        .id;
    let save = first
        .model
        .ref_order
        .iter()
        .find(|node| node.name.as_deref() == Some("Save"))
        .unwrap()
        .id;
    let second = engine
        .look(tab, None, Some(first.model.version), deadline())
        .unwrap();
    assert_eq!(first.model.ref_order, second.model.ref_order);
    assert_eq!(second.since, Some(tabref_core::contract::Since::Gone));

    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default());
    let filled = engine
        .act(
            tab,
            Target::Id(name),
            Action::Fill { text: "Ada".into() },
            deadline(),
        )
        .unwrap();
    assert_eq!(filled.delivery, Delivery::Delivered { verified: true });
    assert!(
        matches!(filled.legacy.unwrap().readback, Some(LegacyReadback::Fill(outcome)) if outcome.observed.as_deref() == Some("Ada"))
    );
    assert_eq!(
        engine
            .look(tab, None, None, deadline())
            .unwrap()
            .model
            .ref_order,
        first.model.ref_order
    );

    let locate = |name: &str| {
        Target::Locate(Locator {
            name: Some(name.into()),
            ..Locator::default()
        })
    };
    let chosen = engine
        .act(
            tab,
            locate("Country"),
            Action::Select {
                option: "Sweden".into(),
            },
            deadline(),
        )
        .unwrap();
    assert!(
        matches!(chosen.legacy.unwrap().readback, Some(LegacyReadback::Select(outcome)) if outcome.value == "se")
    );
    engine
        .act(
            tab,
            Target::Id(save),
            Action::Click { count: 1 },
            deadline(),
        )
        .unwrap();
    assert_eq!(
        engine
            .eval(tab, "document.querySelector('p').textContent", deadline())
            .unwrap(),
        "Saved"
    );
    assert_eq!(
        engine
            .act(
                tab,
                locate("Delete"),
                Action::Click { count: 1 },
                deadline()
            )
            .unwrap_err()
            .code,
        RefusalCode::ElementDisabled
    );
    assert_eq!(
        engine
            .act(
                tab,
                locate("No such button"),
                Action::Click { count: 1 },
                deadline()
            )
            .unwrap_err()
            .code,
        RefusalCode::LocateNotFound
    );

    navigate(
        &mut connection,
        &page,
        &format!("http://127.0.0.1:{port}/next"),
        deadline(),
    )
    .unwrap();
    let mut fresh = LegacyEngine::new(&mut connection, EngineConfig::default());
    assert_eq!(
        fresh
            .act(
                tab,
                Target::Id(save),
                Action::Click { count: 1 },
                deadline()
            )
            .unwrap_err()
            .code,
        RefusalCode::StaleRef
    );
}
