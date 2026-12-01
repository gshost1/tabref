use std::io::{Read, Write};
use std::net::TcpListener;

use tabref_page::{arm_capture_watch, check_capture_watch};

use super::*;

fn fixture(html: &str) -> (common::Chrome, CdpConnection, PageSession, Mirror) {
    let port = serve(&[("/", html)]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
    let mirror = observer(&mut conn, &page);
    (chrome, conn, page, mirror)
}

fn added_text(event: &MirrorEvent, text: &str) -> bool {
    has_record(event, |record| {
        matches!(record, Record::Children { added, .. }
        if added.iter().any(|tree| tree.nodes.iter().any(|node| node.text.as_deref() == Some(text))))
    })
}

#[test]
fn mirror_dom_flood_leaves_the_legacy_event_buffer_intact() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page, mut mirror) = fixture("<div id=host></div>");
    conn.take_events();
    let dropped = conn.dropped_event_count();
    eval(
        &mut conn,
        &page.session_id,
        r#"
        console.log('legacy-buffer-marker');
        const host = document.querySelector('#host');
        for (let i = 0; i < 3000; ++i) host.setAttribute('data-count', i);
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    conn.poll_pending(deadline()).unwrap();
    assert_eq!(conn.dropped_event_count(), dropped);
    let events = conn.take_events();
    assert!(
        events
            .iter()
            .any(|event| event.method == "Runtime.consoleAPICalled"
                && event.params["args"][0]["value"] == "legacy-buffer-marker")
    );
    assert!(events.iter().all(|event| !event.method.starts_with("DOM.")));
    assert!(
        mirror
            .pump(&mut conn, deadline())
            .unwrap()
            .iter()
            .any(|event| has_record(
                event,
                |record| matches!(record, Record::Attr { name, .. } if name == "data-count")
            ))
    );
}

#[test]
fn dump_after_shadow_coverage_binds_skipped_descendants() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page, mut mirror) = fixture("<main></main>");
    mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    eval(
        &mut conn,
        &page.session_id,
        r#"
        const section = document.createElement('section');
        for (let i = 0; i < 40; ++i) {
            const div = document.createElement('div');
            div.id = 'd' + i;
            section.append(div);
        }
        document.querySelector('main').append(section);
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    assert!(
        events.iter().any(
            |event| matches!(&event.kind, MirrorEventKind::ShadowCoverage(r)
        if r.reason == "shadow_subtree_coverage")
        ),
        "{events:?}"
    );
    mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    eval(
        &mut conn,
        &page.session_id,
        "document.querySelector('#d7').attachShadow({mode:'open'}).textContent='after recovery';",
    );
    pump_until(&mut mirror, &mut conn, |events| {
        events
            .iter()
            .any(|event| added_text(event, "after recovery"))
    });
}

#[test]
fn microtask_shadow_is_observed_when_serialized_and_sent_once() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page, mut mirror) = fixture("<main></main>");
    mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    eval(
        &mut conn,
        &page.session_id,
        r#"
        const host = document.createElement('div');
        host.id = 'host';
        document.querySelector('main').append(host);
        queueMicrotask(() => { host.attachShadow({mode:'open'}).textContent='first'; });
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    eval(
        &mut conn,
        &page.session_id,
        "document.querySelector('#host').shadowRoot.firstChild.data='next';",
    );
    let mut events = mirror.pump(&mut conn, deadline()).unwrap();
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    events.extend(mirror.pump(&mut conn, deadline()).unwrap());
    let shadow_nodes = events
        .iter()
        .filter_map(|event| match &event.kind {
            MirrorEventKind::Batch(batch) => Some(&batch.records),
            _ => None,
        })
        .flatten()
        .filter_map(|record| match record {
            Record::Children { added, .. } => Some(added),
            _ => None,
        })
        .flatten()
        .flat_map(|tree| &tree.nodes)
        .filter(|node| node.k == tabref_page::mirror::NodeKind::Shadow)
        .count();
    assert_eq!(shadow_nodes, 1, "{events:?}");
    assert!(events.iter().any(|event| added_text(event, "first")));
    assert!(
        events.iter().any(|event| has_record(
            event,
            |record| matches!(record, Record::Text { text, .. } if text == "next")
        )),
        "{events:?}"
    );
}

#[test]
fn uninstall_stops_the_observer_after_an_unpumped_navigation() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page, mirror) = fixture("<title>first</title>");
    let world = mirror.world_name().to_owned();
    let port = serve(&[("/", "<title>second</title>")]);
    navigate(
        &mut conn,
        &page,
        &format!("http://127.0.0.1:{port}/"),
        deadline(),
    )
    .unwrap();
    let context = conn
        .call(
            "Page.createIsolatedWorld",
            json!({"frameId":page.target_id,"worldName":world}),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap()["executionContextId"]
        .as_u64()
        .unwrap();
    let inspect = |conn: &mut CdpConnection| {
        conn.call("Runtime.evaluate", json!({
        "contextId": context, "expression": "typeof globalThis[Symbol.for('tabref.mirror.v1')]", "returnByValue":true,
    }), Some(&page.session_id), deadline()).unwrap()["result"]["value"].clone()
    };
    assert_eq!(inspect(&mut conn), "object");
    mirror.uninstall(&mut conn, deadline()).unwrap();
    assert_eq!(inspect(&mut conn), "undefined");
}

#[test]
fn opaque_capture_watch_preserves_plain_shadow_tracking() {
    if !live() {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stylesheet = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 8192];
        assert_ne!(stream.read(&mut request).unwrap(), 0);
        let body = "#host { visibility: visible }";
        write!(stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nTiming-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ).unwrap();
    });
    let (_chrome, mut conn, page, mut mirror) = fixture(&format!(
        "<!doctype html><link rel=stylesheet href='http://127.0.0.1:{port}/style.css'><div id=host></div>"
    ));
    stylesheet.join().unwrap();
    assert_eq!(
        eval(
            &mut conn,
            &page.session_id,
            "(() => { try { void document.styleSheets[0].cssRules; } catch (error) { return error.name; } })()"
        ),
        "SecurityError"
    );
    let watch = arm_capture_watch(&mut conn, &page, "opaque-mirror", deadline()).unwrap();
    assert!(
        !watch.blind,
        "opaque stylesheet preparation did not succeed"
    );
    assert_eq!(
        check_capture_watch(&mut conn, &page, &watch, deadline()),
        "same"
    );
    eval(
        &mut conn,
        &page.session_id,
        "document.querySelector('#host').attachShadow({mode:'open'}).textContent='after capture watch';",
    );
    pump_until(&mut mirror, &mut conn, |events| {
        events
            .iter()
            .any(|event| added_text(event, "after capture watch"))
    });
}
