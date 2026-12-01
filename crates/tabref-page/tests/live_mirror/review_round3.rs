use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use super::*;

#[test]
fn flush_finds_shadows_attached_after_dom_content_loaded() {
    if !live() {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let script_port = listener.local_addr().unwrap().port();
    let (release, unblock) = mpsc::channel();
    let script = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 8192];
        assert_ne!(stream.read(&mut request).unwrap(), 0);
        unblock.recv_timeout(Duration::from_secs(15)).unwrap();
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/javascript\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    let port = serve(&[(
        "/",
        &format!(
            r#"
        <div id=h></div><script>
        window.attached = new Promise(resolve => {{
            document.addEventListener('DOMContentLoaded', () => setTimeout(() => {{
                h.attachShadow({{mode:'open'}}).innerHTML = '<b>dcl</b>';
                resolve(true);
                setTimeout(() => h.shadowRoot.firstChild.firstChild.data = 'dcl edit', 800);
            }}, 0));
        }});
        </script><script src="http://127.0.0.1:{script_port}/slow.js"></script>
    "#
        ),
    )]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, "about:blank");
    let mut mirror = observer(&mut conn, &page);
    conn.call(
        "Page.navigate",
        json!({"url":format!("http://127.0.0.1:{port}/")}),
        Some(&page.session_id),
        deadline(),
    )
    .unwrap();
    let started = conn.call("Runtime.evaluate", json!({
        "expression":"new Promise(resolve => { const check = () => window.attached ? resolve(document.readyState) : setTimeout(check, 0); check(); })",
        "awaitPromise":true,
        "returnByValue":true
    }), Some(&page.session_id), deadline()).unwrap();
    assert_eq!(started["result"]["value"], "loading");
    mirror.pump(&mut conn, deadline()).unwrap();
    mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    release.send(()).unwrap();
    script.join().unwrap();
    let attached = conn
        .call(
            "Runtime.evaluate",
            json!({
                "expression":"window.attached",
                "awaitPromise":true,
                "returnByValue":true
            }),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    assert_eq!(attached["result"]["value"], true);

    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    pump_until(&mut mirror, &mut conn, |new| {
        (added_text(&events, "dcl") || added_text(new, "dcl"))
            && (changed_text(&events, "dcl edit") || changed_text(new, "dcl edit"))
    });
}

#[test]
fn legacy_dom_commands_do_not_interrupt_mirror() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<div id=h></div><div id=closed></div><div id=later></div>",
    )]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let closed = element(&dump, "closed");
    mirror.pump(&mut conn, deadline()).unwrap();
    conn.call(
        "DOM.getDocument",
        json!({"depth":0}),
        Some(&page.session_id),
        deadline(),
    )
    .unwrap();
    conn.call("DOM.disable", json!({}), Some(&page.session_id), deadline())
        .unwrap();
    assert!(mirror.pump(&mut conn, deadline()).unwrap().is_empty());
    eval(
        &mut conn,
        &page.session_id,
        r#"
        h.attachShadow({mode:'open'}).innerHTML = '<b>after legacy read</b>';
        document.querySelector('#closed').attachShadow({mode:'closed'}).textContent = 'private';
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    assert!(added_text(&events, "after legacy read"), "{events:?}");
    assert_eq!(
        mirror
            .dump(&mut conn, &page.target_id, None, deadline())
            .unwrap()
            .opaque,
        [closed]
    );
    eval(
        &mut conn,
        &page.session_id,
        r#"
        h.shadowRoot.firstChild.firstChild.data = 'legacy edit';
        later.attachShadow({mode:'open'}).textContent = 'another shadow';
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    assert!(
        changed_text(&events, "legacy edit") && added_text(&events, "another shadow"),
        "{events:?}"
    );
}

fn added_text(events: &[MirrorEvent], text: &str) -> bool {
    events.iter().any(|event| {
        has_record(event, |record| {
            matches!(record, Record::Children { added, .. } if added.iter().any(|tree|
            tree.nodes.iter().any(|node| node.text.as_deref() == Some(text))))
        })
    })
}

fn changed_text(events: &[MirrorEvent], text: &str) -> bool {
    events.iter().any(|event| {
        has_record(
            event,
            |record| matches!(record, Record::Text { text: value, .. } if value == text),
        )
    })
}
