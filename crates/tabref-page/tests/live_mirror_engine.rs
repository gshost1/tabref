#![allow(clippy::unwrap_used)]

mod common;
#[path = "live_mirror_engine/fixtures.rs"]
mod fixtures;

use serde_json::json;
use tabref_core::contract::{Engine, EngineConfig, Item, Since, apply};
use tabref_page::engine::{MirrorConnection, MirrorEngine};
use tabref_page::mirror::MirrorEventKind;

use common::{connect_to, deadline, eval, launch, live, open_tab, serve};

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
    mirror.shutdown(deadline());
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
