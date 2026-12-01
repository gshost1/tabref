#![allow(clippy::unwrap_used)]

mod common;
#[path = "legacy_engine/contract_parity.rs"]
mod contract_parity;
#[path = "legacy_engine/direct_action.rs"]
mod direct_action;

use tabref_cdp::navigate;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActOptions, Action, Delivery, Engine, EngineConfig, Locator, RefusalCode, ScrollTo, Target,
};
use tabref_core::is_ref_able;
use tabref_page::{
    ElementToken, LegacyEngine, OutlineInput, RefLabel, build_outline, capture_dom, frame_owner_in,
    outline_of, read_viewport, snapshot_page,
};

use common::{connect_to, deadline, find, launch, live, open_tab, serve};
use direct_action::direct_action;

const FORM: &str = r#"<!doctype html><title>Form</title>
<label>Name <input id="name"></label>
<label>Country <select><option>Norway</option><option value="se">Sweden</option></select></label>
<button onclick="document.querySelector('p').textContent='Saved'">Save</button>
<button disabled>Delete</button>
<p>Draft</p>"#;

const PARITY: &str = r#"<!doctype html><title>Parity</title>
<label>Name <input id="name"></label>
<label>Country <select><option>Norway</option><option value="se">Sweden</option></select></label>
<button onclick="document.querySelector('p').textContent='Saved'">Save</button>
<label>File <input id="file" type="file"></label>
<p>Draft</p>
<section aria-label="Inbox" style="height:100px;overflow:auto"><button>Scroll here</button><div style="height:4000px"></div></section>
<section aria-label="Twice" style="height:100px;overflow:auto"><p style="height:200px">First</p></section>
<section aria-label="Twice" style="height:100px;overflow:auto"><p style="height:200px">Second</p></section>"#;

#[test]
fn actions_match_the_direct_path_on_twin_tabs() {
    if !live() {
        return;
    }
    let port = serve(&[("/", PARITY)]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let url = format!("http://127.0.0.1:{port}/");
    let direct = open_tab(&mut connection, &url);
    let adapted = open_tab(&mut connection, &url);
    let snapshot = snapshot_page(&mut connection, &direct, deadline()).unwrap();
    let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    for (role, name, action) in [
        ("textfield", "Name", Action::Fill { text: "Ada".into() }),
        (
            "combobox",
            "Country",
            Action::Select {
                option: "Sweden".into(),
            },
        ),
        (
            "textfield",
            "Name",
            Action::Press {
                key: "b".into(),
                in_target: true,
            },
        ),
        ("button", "Save", Action::Click { count: 1 }),
        (
            "button",
            "Scroll here",
            Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 }),
        ),
        ("button", "File", Action::Upload { files: vec![file] }),
    ] {
        let (_, token) = find(&snapshot, role, name);
        let expected = direct_action(&mut connection, &direct, &token, &action);
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let target = match &action {
            Action::Scroll(_) => Target::Block("Inbox".into()),
            Action::Upload { .. } => Target::Css("#file".into()),
            _ => Target::Locate(Locator {
                name: Some(name.into()),
                ..Locator::default()
            }),
        };
        let result = engine
            .act(
                &adapted.target_id,
                target,
                action.clone(),
                ActOptions::default(),
                deadline(),
            )
            .unwrap();
        let mut actual = result.legacy.unwrap();
        let known = std::mem::take(&mut actual.known);
        if !matches!(action, Action::Upload { .. } | Action::Scroll(_)) {
            assert!(!known.is_empty());
            assert!(
                known
                    .iter()
                    .all(|raw| ElementToken::parse(raw).unwrap().target_id == adapted.target_id)
            );
        }
        assert_eq!(actual, expected, "{action:?}");
    }
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let step = Action::Scroll(ScrollTo::By { dx: 0.0, dy: 10.0 });
    for (label, action, code, count) in [
        ("inbox", step.clone(), RefusalCode::LocateNotFound, 0),
        ("Twice", step, RefusalCode::LocateAmbiguous, 2),
        (
            "Inbox",
            Action::Click { count: 1 },
            RefusalCode::TargetKind,
            0,
        ),
    ] {
        let target = Target::Block(label.into());
        let refusal = engine
            .act(
                &adapted.target_id,
                target,
                action,
                ActOptions::default(),
                deadline(),
            )
            .unwrap_err();
        assert_eq!((refusal.code, refusal.candidates.len()), (code, count));
    }
}

#[test]
fn lifted_cross_site_frame_matches_the_direct_outline_and_keeps_ids() {
    if !live() {
        return;
    }
    let inner = serve(&[(
        "/inner",
        r#"<!doctype html><title>Inner</title>
<h2>Consent</h2><p>Please choose whether to accept cookies before continuing to the site.</p><button>Agree</button>"#,
    )]);
    let html = format!(
        r#"<!doctype html><title>Outer</title><p>Outer text</p>
<iframe style="position:fixed;inset:0;width:100vw;height:100vh" src="http://localhost:{inner}/inner"></iframe>"#
    );
    let outer = serve(&[("/", &html)]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{outer}/"));
    let snapshot = snapshot_page(&mut connection, &page, deadline()).unwrap();
    let (_, button) = find(&snapshot, "button", "Agree");
    assert_ne!(button.target_id, page.target_id);
    let child =
        tabref_cdp::attach_to_target(&mut connection, &button.target_id, deadline()).unwrap();
    let owner = frame_owner_in(&mut connection, &page, &child.target_id, deadline())
        .unwrap()
        .unwrap();
    let mut direct = OutlineInput {
        trees: capture_dom(&mut connection, &page, deadline()).unwrap(),
        viewport: read_viewport(&mut connection, &page, deadline()).unwrap(),
        ..OutlineInput::default()
    };
    direct.frames.insert(
        (page.target_id.clone(), owner),
        capture_dom(&mut connection, &child, deadline()).unwrap(),
    );
    let mut labels = Vec::new();
    for (node, _) in snapshot.preorder() {
        if !is_ref_able(node) {
            continue;
        }
        let Some(token) = node
            .identity
            .retained_object
            .as_deref()
            .and_then(|raw| ElementToken::parse(raw).ok())
        else {
            continue;
        };
        let label = format!("e{}", labels.len() + 1);
        labels.push(label.clone());
        direct.refs.insert(
            (token.target_id, token.backend_node_id),
            RefLabel {
                ref_text: label,
                role: node.role.clone(),
                name: node.display_name().map(str::to_owned),
                value: node.identity.value.clone(),
                states: node.presentation.states.clone(),
                clickable: node.role != "cell"
                    && node
                        .presentation
                        .available_actions
                        .iter()
                        .any(|action| action == tabref_core::capability::CLICK),
            },
        );
    }
    let expected = build_outline(&direct);
    assert_eq!(expected.dialogs[0].label.as_deref(), Some("Consent"));
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let first = engine
        .look(&page.target_id, None, None, deadline())
        .unwrap();
    assert_eq!(
        outline_of(&first.model, |id| {
            first
                .model
                .ref_order
                .iter()
                .position(|node| node.id == id)
                .map(|index| labels[index].clone())
        }),
        expected
    );
    let same_engine = engine
        .look(&page.target_id, None, None, deadline())
        .unwrap();
    let fresh = LegacyEngine::new(&mut connection, EngineConfig::default(), None)
        .look(&page.target_id, None, None, deadline())
        .unwrap();
    for other in [same_engine.model, fresh.model] {
        assert_eq!(other.body, first.model.body);
        assert_eq!(other.dialogs, first.model.dialogs);
        assert_eq!(other.ref_order, first.model.ref_order);
    }
}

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
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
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

    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let filled = engine
        .act(
            tab,
            Target::Id(name),
            Action::Fill { text: "Ada".into() },
            ActOptions::default(),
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
            ActOptions::default(),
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
            ActOptions::default(),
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
                ActOptions::default(),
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
                ActOptions::default(),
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
    let mut fresh = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    assert_eq!(
        fresh
            .act(
                tab,
                Target::Id(save),
                Action::Click { count: 1 },
                ActOptions::default(),
                deadline()
            )
            .unwrap_err()
            .code,
        RefusalCode::StaleRef
    );
}
