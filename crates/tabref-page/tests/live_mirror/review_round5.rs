use super::*;

fn deep_html(depth: usize) -> String {
    format!(
        "<div id=shallow></div>{}<div id=deep></div>{}",
        "<div>".repeat(depth),
        "</div>".repeat(depth)
    )
}

fn covered(event: &MirrorEvent, frame: &str, doc: &str) -> bool {
    event.frame_id == frame
        && matches!(&event.kind, MirrorEventKind::ShadowCoverage(r)
            if r.doc == doc && r.reason == "shadow_subtree_coverage")
}

fn same_process_frame(mirror: &Mirror, page: &PageSession) -> String {
    mirror
        .frames()
        .find(|world| world.frame_id != page.target_id && world.session_id == page.session_id)
        .expect("same-process iframe")
        .frame_id
        .clone()
}

#[test]
fn every_deep_dump_reports_partial_closed_host_coverage_for_its_own_frame() {
    if !live() {
        return;
    }
    let fixture = deep_html(320);
    let main = format!("<iframe id=child src=/child></iframe>{fixture}");
    let port = serve(&[("/", &main), ("/child", &fixture)]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
    eval(&mut conn, &page.session_id, "
        for (const doc of [document, document.querySelector('#child').contentDocument]) {
            for (const id of ['shallow', 'deep']) doc.getElementById(id).attachShadow({mode:'closed'});
        }
    ");
    let mut mirror = observer(&mut conn, &page);
    mirror.pump(&mut conn, deadline()).unwrap();
    let child = same_process_frame(&mirror, &page);
    for frame in [&page.target_id, &child, &page.target_id, &child] {
        let dump = mirror.dump(&mut conn, frame, None, deadline()).unwrap();
        assert_eq!(dump.opaque, [element(&dump, "shallow")]);
        let events = mirror.pump(&mut conn, deadline()).unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| covered(event, frame, &dump.doc))
                .count(),
            1
        );
    }
    assert_alive(&mut conn, &page);
}

#[test]
fn deferred_deepening_of_an_added_section_does_not_crash_the_tab() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page) = open_fixture("<main></main>");
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    mirror.pump(&mut conn, deadline()).unwrap();
    eval(
        &mut conn,
        &page.session_id,
        "document.querySelector('main').append(document.createElement('section'));",
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    eval(
        &mut conn,
        &page.session_id,
        &format!(
            "document.querySelector('section').innerHTML = {}",
            json!(deep_html(160))
        ),
    );
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    assert!(
        events
            .iter()
            .any(|event| covered(event, &page.target_id, &dump.doc))
    );
    assert_streams(
        &mut mirror,
        &mut conn,
        &page,
        &page.target_id,
        "document.querySelector('#deep').setAttribute('title', 'still live')",
    );
}

#[test]
fn newly_loaded_deep_same_process_iframe_does_not_crash_the_tab() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page) = open_fixture("<main></main>");
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    mirror.pump(&mut conn, deadline()).unwrap();
    let loaded = conn
        .call(
            "Runtime.evaluate",
            json!({
                "expression": format!("new Promise(resolve => {{
            const iframe = document.createElement('iframe'); iframe.id = 'child';
            iframe.onload = () => resolve(iframe.contentDocument.querySelector('#deep') !== null);
            iframe.srcdoc = {}; document.querySelector('main').append(iframe);
        }})", json!(deep_html(150))),
                "awaitPromise": true, "returnByValue": true,
            }),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    assert_eq!(loaded["result"]["value"], true, "{loaded}");
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    assert!(
        events
            .iter()
            .any(|event| covered(event, &page.target_id, &dump.doc))
    );
    let child = same_process_frame(&mirror, &page);
    let dump = mirror.dump(&mut conn, &child, None, deadline()).unwrap();
    assert!(
        mirror
            .pump(&mut conn, deadline())
            .unwrap()
            .iter()
            .any(|event| covered(event, &child, &dump.doc))
    );
    assert_streams(
        &mut mirror,
        &mut conn,
        &page,
        &child,
        "document.querySelector('#child').contentDocument.querySelector('#deep').setAttribute('title', 'still live')",
    );
}

fn assert_streams(
    mirror: &mut Mirror,
    conn: &mut CdpConnection,
    page: &PageSession,
    frame: &str,
    expression: &str,
) {
    eval(conn, &page.session_id, expression);
    mirror.flush(conn, frame, deadline()).unwrap();
    pump_until(mirror, conn, |events| {
        events.iter().any(|event| event.frame_id == frame && has_record(event, |record|
        matches!(record, Record::Attr { name, value, .. } if name == "title" && value.as_deref() == Some("still live"))
    ))
    });
    assert_alive(conn, page);
}

fn assert_alive(conn: &mut CdpConnection, page: &PageSession) {
    assert_eq!(
        eval(conn, &page.session_id, "document.readyState"),
        "complete"
    );
    assert!(
        !conn
            .take_events()
            .iter()
            .any(|event| event.method == "Inspector.targetCrashed")
    );
}
