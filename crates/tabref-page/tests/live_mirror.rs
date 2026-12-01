#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;
#[path = "live_mirror/review.rs"]
mod review;
#[path = "live_mirror/review_round2.rs"]
mod review_round2;
#[path = "live_mirror/review_round3.rs"]
mod review_round3;
#[path = "live_mirror/review_round7.rs"]
mod review_round7;
#[path = "live_mirror/review_round8.rs"]
mod review_round8;

use serde_json::json;
use tabref_cdp::{CdpConnection, PageSession, navigate};
use tabref_page::mirror::{Dump, Hello, Mirror, MirrorEvent, MirrorEventKind, NodeId, Record};
use tabref_page::snapshot_page;

use common::{
    assert_replays_frames, connect_to, deadline, eval, find, frames_fixture, launch, live,
    open_tab, pump_until, serve,
};

fn observer(connection: &mut CdpConnection, page: &PageSession) -> Mirror {
    Mirror::install(connection, page, deadline()).unwrap()
}

fn hellos(events: &[MirrorEvent]) -> impl Iterator<Item = (&MirrorEvent, &Hello)> {
    events.iter().filter_map(|event| match &event.kind {
        MirrorEventKind::Hello(hello) => Some((event, hello)),
        _ => None,
    })
}

fn element(dump: &Dump, id: &str) -> NodeId {
    dump.nodes
        .iter()
        .find(|node| node.attrs.get("id").is_some_and(|attr| attr == id))
        .unwrap()
        .id
}

#[test]
fn replays_document_shadow_and_iframe_mutations_to_the_fresh_dump() {
    if live() {
        assert_replays_frames(frames_fixture());
    }
}

#[test]
fn isolated_from_page_and_new_document_on_navigation_and_reload() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<title>First</title>"),
        ("/second", "<title>Second</title>"),
    ]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let start = format!("http://127.0.0.1:{port}");
    let page = open_tab(&mut connection, &start);
    let inspect = "({ keys: Object.keys(window).sort(), dom: document.documentElement.outerHTML })";
    let before = eval(&mut connection, &page.session_id, inspect);
    let mut mirror = observer(&mut connection, &page);
    let first = mirror.pump(&mut connection, deadline()).unwrap();
    let first = &hellos(&first).next().unwrap().1.doc;
    assert_eq!(eval(&mut connection, &page.session_id, inspect), before);
    assert_eq!(
        eval(
            &mut connection,
            &page.session_id,
            &format!("typeof window[{}]", json!(mirror.binding_name()))
        ),
        "undefined"
    );
    assert_eq!(
        eval(
            &mut connection,
            &page.session_id,
            "typeof window[Symbol.for('tabref.mirror.v1')]"
        ),
        "undefined"
    );
    navigate(
        &mut connection,
        &page,
        &format!("{start}/second"),
        deadline(),
    )
    .unwrap();
    let change = pump_until(&mut mirror, &mut connection, |events| {
        hellos(events).next().is_some()
    });
    let second = &hellos(&change).next().unwrap().1.doc;
    assert_ne!(first, second);
    connection
        .call("Page.reload", json!({}), Some(&page.session_id), deadline())
        .unwrap();
    let reload = pump_until(&mut mirror, &mut connection, |events| {
        hellos(events).next().is_some()
    });
    let (event, hello) = hellos(&reload).next().unwrap();
    assert_eq!(event.frame_id, page.target_id);
    assert_ne!(hello.doc, *second);
}

#[test]
fn new_oopif_observes_its_load_script_and_reports_detach() {
    if !live() {
        return;
    }
    let early = r#"<title>Early</title><main id=early></main><script>
        const main = document.querySelector('main');
        main.setAttribute('data-early','loaded');
        main.append(document.createTextNode('startup'));
        </script>"#;
    let port = serve(&[("/", "<title>Outer</title>"), ("/early", early)]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut connection, &page);
    eval(
        &mut connection,
        &page.session_id,
        &format!(
            r#"(() => {{
        const frame = document.createElement('iframe');
        frame.src = 'http://localhost:{port}/early';
        document.body.append(frame);
    }})()"#
        ),
    );
    let events = pump_until(&mut mirror, &mut connection, |events| {
        events.iter().any(|event| {
            event.session_id != page.session_id
                && has_record(event, |record| {
                    matches!(record, Record::Attr { name, value: Some(value), .. }
                if name == "data-early" && value == "loaded")
                })
        })
    });
    let (child, _) = hellos(&events)
        .find(|(event, hello)| event.session_id != page.session_id && hello.url.ends_with("/early"))
        .unwrap();
    let owner = mirror
        .dump(&mut connection, &page.target_id, None, deadline())
        .unwrap()
        .nodes
        .into_iter()
        .find(|node| node.tag.as_deref() == Some("iframe"))
        .unwrap()
        .id;
    assert_eq!(
        mirror
            .frame_owner(
                &mut connection,
                &page.target_id,
                &child.frame_id,
                deadline()
            )
            .unwrap(),
        Some(owner)
    );
    eval(
        &mut connection,
        &page.session_id,
        "document.querySelector('iframe').remove()",
    );
    pump_until(&mut mirror, &mut connection, |events| {
        events.iter().any(|event| {
            event.frame_id == child.frame_id && event.kind == MirrorEventKind::FrameGone
        })
    });
}

fn has_record(event: &MirrorEvent, check: impl Fn(&Record) -> bool) -> bool {
    matches!(&event.kind, MirrorEventKind::Batch(batch) if batch.records.iter().any(check))
}

#[test]
fn input_properties_and_programmatic_changes_with_node_round_trip() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        r#"<input id=text><input type=checkbox id=check>
        <select id=picked><option>first</option><option>second</option></select>"#,
    )]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut connection, &page);
    let dump = mirror
        .dump(&mut connection, &page.target_id, None, deadline())
        .unwrap();
    let text = element(&dump, "text");
    let check = element(&dump, "check");
    let picked = element(&dump, "picked");
    let object = mirror
        .node_object(&mut connection, &page.target_id, text, deadline())
        .unwrap()
        .unwrap();
    assert!(!object.object_id.is_empty());
    assert_eq!(
        mirror
            .id_of(
                &mut connection,
                &page.target_id,
                object.backend_node_id,
                deadline()
            )
            .unwrap(),
        Some(text)
    );
    eval(
        &mut connection,
        &page.session_id,
        "document.querySelector('#text').focus()",
    );
    connection
        .call(
            "Input.insertText",
            json!({ "text": "typed" }),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    let rect = mirror
        .facts(&mut connection, &page.target_id, &[check], deadline())
        .unwrap()
        .remove(0)
        .rect;
    for kind in ["mousePressed", "mouseReleased"] {
        connection
            .call(
                "Input.dispatchMouseEvent",
                json!({
                    "type": kind, "x": rect.x + rect.width / 2.0, "y": rect.y + rect.height / 2.0,
                    "button": "left", "clickCount": 1
                }),
                Some(&page.session_id),
                deadline(),
            )
            .unwrap();
    }
    eval(
        &mut connection,
        &page.session_id,
        "document.querySelector('#text').value='scripted'; document.querySelector('select').selectedIndex=1",
    );
    mirror
        .flush(&mut connection, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut connection, deadline()).unwrap();
    for expected in ["typed", "scripted"] {
        assert!(events.iter().any(|event| has_record(event, |record| {
            matches!(record, Record::Prop { id, properties } if *id == text && properties.value.as_deref() == Some(expected))
        })), "{events:?}");
    }
    assert!(events.iter().any(|event| has_record(event, |record|
        matches!(record, Record::Prop { id, properties } if *id == check && properties.checked == Some(true)))), "{events:?}");
    assert!(events.iter().any(|event| has_record(event, |record|
        matches!(record, Record::Prop { id, properties } if *id == picked && properties.selected_index == Some(1)))), "{events:?}");
}

#[test]
fn legacy_snapshot_preserves_the_existing_oopif_stream() {
    if !live() {
        return;
    }
    let port = frames_fixture();
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut connection, &page);
    let child = mirror
        .frames()
        .find(|world| world.session_id != page.session_id)
        .unwrap()
        .clone();
    let snapshot = snapshot_page(&mut connection, &page, deadline()).unwrap();
    assert!(
        !connection.is_session_detached(&child.session_id),
        "snapshot detached the mirror's OOPIF session"
    );
    let (_, child_button) = find(&snapshot, "button", "Frame control");
    assert!(
        snapshot
            .preorder()
            .iter()
            .any(|(_, origin)| origin.is_some_and(|origin| origin.target_id == child.frame_id)),
        "{child_button:?}"
    );
    eval(
        &mut connection,
        &child.session_id,
        "document.querySelector('button').setAttribute('data-after','snapshot')",
    );
    mirror
        .flush(&mut connection, &child.frame_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut connection, deadline()).unwrap();
    assert!(events.iter().any(|event| event.session_id == child.session_id && has_record(event, |record|
        matches!(record, Record::Attr { name, value: Some(value), .. } if name == "data-after" && value == "snapshot"))));
}

#[test]
fn reports_closed_hosts_and_late_open_roots_without_observing_closed_children() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        r#"<div id=closed></div><x-late></x-late>
        <script>document.querySelector('#closed').attachShadow({mode:'closed'}).textContent='secret fixture';</script>"#,
    )]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut connection, &page);
    let dump = mirror
        .dump(&mut connection, &page.target_id, None, deadline())
        .unwrap();
    let closed = element(&dump, "closed");
    assert_eq!(dump.opaque, [closed]);
    assert!(
        !dump
            .nodes
            .iter()
            .any(|node| node.text.as_deref() == Some("secret fixture"))
    );
    eval(
        &mut connection,
        &page.session_id,
        r#"
        customElements.define('x-late', class extends HTMLElement {
            constructor() { super(); this.attachShadow({mode:'open'}).textContent='late'; }
        });
        const added = document.createElement('div');
        added.id='added'; added.attachShadow({mode:'closed'}); document.body.append(added);
    "#,
    );
    mirror
        .flush(&mut connection, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut connection, deadline()).unwrap();
    let next = mirror
        .dump(&mut connection, &page.target_id, None, deadline())
        .unwrap();
    let added = element(&next, "added");
    assert_eq!(next.opaque, [closed, added]);
    assert!(events.iter().any(|event| has_record(event, |record| matches!(record,
        Record::Children { added, .. } if added.iter().any(|tree| tree.nodes.iter().any(|node| node.text.as_deref() == Some("late")))))));
}

#[test]
fn truncated_unknown_id_arrives_as_a_batch_but_javascript_overflow_resyncs() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<title>Budget</title><main><p id=outside>text</p></main>",
    )]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut connection, &page);
    let small = mirror
        .dump(&mut connection, &page.target_id, Some(2), deadline())
        .unwrap();
    assert_eq!(small.nodes.len(), 2);
    assert!(small.nodes_left >= 5);
    eval(
        &mut connection,
        &page.session_id,
        "document.querySelector('#outside').setAttribute('changed','1')",
    );
    mirror
        .flush(&mut connection, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut connection, deadline()).unwrap();
    assert!(events.iter().any(|event| {
        matches!(&event.kind, MirrorEventKind::Batch(batch) if batch.records.iter().any(|record|
            matches!(record, Record::Attr { id, name, .. } if name == "changed" && !small.nodes.iter().any(|node| node.id == *id))))
    }), "{events:?}");
    assert!(
        !events
            .iter()
            .any(|event| matches!(event.kind, MirrorEventKind::Resync(_))),
        "{events:?}"
    );
    for (script, reason) in [
        (
            "for (let i=0;i<5001;i++) document.body.setAttribute('changed',i)",
            "record_overflow",
        ),
        (
            "document.querySelector('#outside').setAttribute('changed','é'.repeat(600000))",
            "byte_overflow",
        ),
    ] {
        eval(&mut connection, &page.session_id, script);
        mirror
            .flush(&mut connection, &page.target_id, deadline())
            .unwrap();
        let events = mirror.pump(&mut connection, deadline()).unwrap();
        assert!(events.iter().any(|event| matches!(&event.kind, MirrorEventKind::Resync(resync) if resync.reason == reason)), "{events:?}");
    }
}
