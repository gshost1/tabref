#![allow(clippy::unwrap_used)]

mod common;

use serde_json::json;
use tabref_page::engine::MirrorConnection;
use tabref_page::mirror::MirrorEventKind;

use common::{connect_to, deadline, eval, launch, live, open_tab, serve};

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
