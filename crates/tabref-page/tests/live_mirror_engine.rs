#![allow(clippy::unwrap_used)]

mod common;
#[path = "live_mirror_engine/desk.rs"]
mod desk;
#[path = "live_mirror_engine/element_kind.rs"]
mod element_kind;
#[path = "live_mirror_engine/fixtures.rs"]
mod fixtures;
#[path = "live_mirror_engine/native_inputs.rs"]
mod native_inputs;
#[path = "live_mirror_engine/observation_failure.rs"]
mod observation_failure;
#[path = "live_mirror_engine/password.rs"]
mod password;
#[path = "live_mirror_engine/resolution.rs"]
mod resolution;
#[path = "live_mirror_engine/review.rs"]
mod review;
#[path = "live_mirror_engine/round_one.rs"]
mod round_one;

use serde_json::json;
use tabref_core::contract::{
    ActOptions, Action, Deadline, Engine, EngineConfig, Item, Locator, Since, Target, WaitFor,
    apply,
};
use tabref_page::LegacyEngine;
use tabref_page::engine::{MirrorConnection, MirrorEngine};
use tabref_page::mirror::MirrorEventKind;

use common::{connect_to, deadline, eval, launch, live, open_tab, serve};

#[test]
fn shared_and_owned_looks_return_equal_models_on_both_engines() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<main><button>Go</button><button>Outside</button></main>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;

    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let owned = mirror.look(tab, None, None, deadline()).unwrap();
    let shared = mirror.look_shared(tab, None, None, deadline()).unwrap();
    assert_eq!(shared.model.as_ref(), &owned.model, "Mirror");
    let root = Some(owned.model.ref_order[0].id);
    let scoped = mirror.look_shared(tab, root, None, deadline()).unwrap();
    assert_ne!(scoped.model.body, shared.model.body);
    let full_again = mirror.look_shared(tab, None, None, deadline()).unwrap();
    assert!(std::sync::Arc::ptr_eq(&shared.model, &full_again.model));
    let scoped_again = mirror.look_shared(tab, root, None, deadline()).unwrap();
    let scoped_owned = mirror.look(tab, root, None, deadline()).unwrap();
    assert_eq!(scoped_again.model.as_ref(), &scoped_owned.model);
    assert_eq!(scoped.model, scoped_again.model);
    mirror.shutdown(deadline());

    let mut connection = connect_to(&chrome);
    let (owned, scoped_owned, full_again_owned) = {
        let mut legacy = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let full = legacy.look(tab, None, None, deadline()).unwrap();
        let root = Some(full.model.ref_order[0].id);
        let scoped = legacy.look(tab, root, None, deadline()).unwrap();
        let full_again = legacy.look(tab, None, None, deadline()).unwrap();
        (full, scoped, full_again)
    };
    let mut legacy = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let shared = legacy.look_shared(tab, None, None, deadline()).unwrap();
    let root = Some(shared.model.ref_order[0].id);
    let scoped = legacy.look_shared(tab, root, None, deadline()).unwrap();
    let full_again = legacy.look_shared(tab, None, None, deadline()).unwrap();
    assert_eq!(shared.model.as_ref(), &owned.model, "Legacy");
    assert_ne!(scoped.model.body, shared.model.body);
    assert_eq!(scoped.model.as_ref(), &scoped_owned.model);
    assert_eq!(full_again.model.as_ref(), &full_again_owned.model);
    assert_eq!(full_again.model.body, shared.model.body);
}

#[test]
fn the_first_look_can_be_scoped_without_affecting_a_full_look() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<main><button>Go</button><button>Outside</button></main>",
    )]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let check = |engine: &mut dyn Engine| {
        let root = engine
            .resolve(
                tab,
                &Target::Locate(Locator {
                    name: Some("Go".into()),
                    ..Locator::default()
                }),
                None,
                deadline(),
            )
            .unwrap();
        let scoped = engine
            .look_shared(tab, Some(root), None, deadline())
            .unwrap();
        let full = engine.look_shared(tab, None, None, deadline()).unwrap();
        assert_ne!(scoped.model.body, full.model.body);
        assert!(full.model.ref_order.iter().any(|entry| entry.id == root));
        assert_eq!(full.model.ref_order.len(), 2);
    };
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    check(&mut mirror);
    mirror.shutdown(deadline());
    check(&mut LegacyEngine::new(
        &mut connection,
        EngineConfig::default(),
        None,
    ));
}

#[test]
fn mirror_projects_and_applies_incremental_changes() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<p>original</p><button>Go</button>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let first = mirror.look(tab, None, None, deadline()).unwrap().model;
    let Item::Block(paragraph) = &first.body.items[0] else {
        panic!("expected paragraph")
    };
    let scoped = mirror
        .look(tab, Some(paragraph.id), None, deadline())
        .unwrap();
    assert_eq!(scoped.model.body, *paragraph);
    assert_eq!(first.ref_order[0].name.as_deref(), Some("Go"));
    eval(
        &mut command,
        &page.session_id,
        "document.querySelector('p').firstChild.data = 'changed'; document.querySelector('button').textContent = 'Done'",
    );
    let after = mirror
        .look(tab, None, Some(first.version), deadline())
        .unwrap();
    let Some(Since::Changes(changes)) = after.since else {
        panic!("expected change set")
    };
    assert_eq!(apply(&first, &changes).unwrap(), after.model);
    assert_eq!(after.model.ref_order[0].name.as_deref(), Some("Done"));
    assert_eq!(after.model.ref_order[0].id, first.ref_order[0].id);
    let lines = || {
        let path = std::env::var_os("TABREF_MIRROR_VERIFY")?;
        let log = std::fs::read_to_string(path).unwrap();
        Some(
            log.lines()
                .filter(|entry| {
                    let entry: serde_json::Value = serde_json::from_str(entry).unwrap();
                    entry["tab"].as_str() == Some(tab)
                })
                .count(),
        )
    };
    let before_wait = lines();
    mirror
        .wait(tab, WaitFor::Text("changed".into()), deadline())
        .unwrap();
    assert_eq!(lines(), before_wait.map(|count| count + 1));
    mirror.shutdown(deadline());
}

#[test]
fn link_burst_survives_background_tick_deadline() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button>Keep</button><main></main>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let first = engine.look(tab, None, None, deadline()).unwrap().model;
    let keep = first.ref_order[0].id;
    eval(
        &mut command,
        &page.session_id,
        "document.querySelector('main').innerHTML = Array.from({length: 1500}, (_, i) => '<a href=\"#' + i + '\">Link ' + i + '</a>').join('')",
    );
    std::thread::sleep(std::time::Duration::from_millis(500));
    let start = std::time::Instant::now();
    engine.tick(Deadline::after(50).unwrap());
    assert!(matches!(
        engine.changes_since(tab, first.version).unwrap(),
        Since::Changes(_)
    ));
    let after = engine
        .look(tab, None, None, Deadline::after(60_000).unwrap())
        .unwrap()
        .model;
    eprintln!(
        "1,500 new controls: {:.3} ms/control including tick, catch-up and look",
        start.elapsed().as_secs_f64() * 1000.0 / 1500.0,
    );
    assert_eq!(after.body.id, first.body.id);
    assert_eq!(after.dialogs.id, first.dialogs.id);
    assert_eq!(after.ref_order[0].id, keep);
    assert_eq!(after.ref_order.len(), 1501);
    engine.read_element(tab, keep, deadline()).unwrap();
    assert_eq!(
        engine
            .act(
                tab,
                Target::Id(keep),
                Action::Click { count: 1 },
                ActOptions::default(),
                deadline()
            )
            .unwrap()
            .target,
        keep,
    );
    engine.shutdown(deadline());
}

#[test]
fn connection_owner_pumps_independent_tabs_and_releases_them() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<p>original</p>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let mut owner = MirrorConnection::new(connect_to(&chrome));
    let url = format!("http://127.0.0.1:{port}/");
    let first = open_tab(&mut command, &url);
    let second = open_tab(&mut command, &url);
    for page in [&first, &second] {
        owner.hold(&page.target_id, deadline()).unwrap();
    }
    let initial = owner.tick(deadline());
    for page in [&first, &second] {
        assert!(initial[&page.target_id].iter().any(|event| {
            event.frame_id == page.target_id && matches!(event.kind, MirrorEventKind::Hello(_))
        }));
    }

    eval(
        &mut command,
        &second.session_id,
        "document.querySelector('p').textContent = 'second'",
    );
    owner
        .with_tab(&second.target_id, |connection, page, observer, _| {
            observer
                .flush(connection, &page.target_id, deadline())
                .unwrap();
        })
        .unwrap();
    let changes = owner.tick(deadline());
    assert!(!changes.contains_key(&first.target_id));
    assert!(
        changes[&second.target_id]
            .iter()
            .any(|event| matches!(event.kind, MirrorEventKind::Batch(_)))
    );

    owner.release(&first.target_id, deadline());
    assert!(owner.with_tab(&first.target_id, |_, _, _, _| ()).is_none());
    command
        .call(
            "Target.closeTarget",
            json!({"targetId": second.target_id}),
            None,
            deadline(),
        )
        .unwrap();
    let by = deadline();
    loop {
        let events = owner.tick(by);
        if events.get(&second.target_id).is_some_and(|events| {
            events.iter().any(|event| {
                event.frame_id == second.target_id
                    && matches!(event.kind, MirrorEventKind::FrameGone)
            })
        }) {
            break;
        }
        assert!(!by.is_expired());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(owner.with_tab(&second.target_id, |_, _, _, _| ()).is_none());
    owner.shutdown(deadline());
}
