use std::thread;
use std::time::Duration;

use super::*;

#[path = "review_round5.rs"]
mod review_round5;

fn open_fixture(html: &str) -> (impl Drop, CdpConnection, PageSession) {
    let port = serve(&[("/", html)]);
    let chrome = launch();
    let mut connection = connect_to(&chrome);
    let page = open_tab(&mut connection, &format!("http://127.0.0.1:{port}/"));
    (chrome, connection, page)
}

#[test]
fn flush_discovers_plain_shadow_attachments_at_any_depth_once() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<main></main>")]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    for depth in [0, 100, 300] {
        let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
        eval(
            &mut conn,
            &page.session_id,
            &format!(
                "let host = document.body; for (let i = 0; i <= {depth}; ++i) host = host.appendChild(document.createElement('div')); host.id = 'tracked';"
            ),
        );
        let mut mirror = observer(&mut conn, &page);
        let dump = mirror
            .dump(&mut conn, &page.target_id, None, deadline())
            .unwrap();
        let deep = element(&dump, "tracked");
        mirror.pump(&mut conn, deadline()).unwrap();
        eval(&mut conn, &page.session_id,
            "const root = document.querySelector('#tracked').attachShadow({mode:'open'});
             root.textContent='deep shadow';
             root.appendChild(document.createElement('div')).attachShadow({mode:'open'}).textContent='nested';");
        let attachments = |events: &[MirrorEvent]| {
            events.iter().flat_map(|event| match &event.kind {
            MirrorEventKind::Batch(batch) => batch.records.as_slice(),
            _ => &[],
        }).filter(|record| matches!(record, Record::Children { target, added, .. }
            if *target == deep && added.iter().any(|tree| tree.nodes.iter().any(|node| node.text.as_deref() == Some("deep shadow")))
                && added.iter().any(|tree| tree.nodes.iter().any(|node| node.text.as_deref() == Some("nested"))))).count()
        };
        assert!(mirror.pump(&mut conn, deadline()).unwrap().is_empty());
        mirror
            .flush(&mut conn, &page.target_id, deadline())
            .unwrap();
        assert_eq!(attachments(&mirror.pump(&mut conn, deadline()).unwrap()), 1);
        mirror
            .flush(&mut conn, &page.target_id, deadline())
            .unwrap();
        assert!(mirror.pump(&mut conn, deadline()).unwrap().is_empty());
    }
}

#[test]
fn lone_surrogates_and_a_300_level_dom_round_trip() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page) =
        open_fixture("<title>test</title><p id=text>start</p><input id=value><main></main>");
    eval(
        &mut conn,
        &page.session_id,
        r#"
        let parent = document.querySelector('main');
        for (let i = 0; i < 300; i++) parent = parent.appendChild(document.createElement('div'));
        parent.id = 'deepest';
    "#,
    );
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let host = element(&dump, "text");
    let text = dump.nodes.iter().find(|node| node.id == host).unwrap().kids[0];
    let input = element(&dump, "value");
    let deepest = element(&dump, "deepest");
    assert!(dump.nodes.len() >= 300);
    eval(
        &mut conn,
        &page.session_id,
        r#"
        const host = document.querySelector('#text');
        host.firstChild.data = '\ud83d';
        host.setAttribute('data-invalid', '\ud800');
        document.querySelector('input').value = '\udc00';
        document.title = '\ud83d';
        void 0;
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    for event in &events {
        assert!(
            !matches!(event.kind, MirrorEventKind::Resync(_)),
            "{event:?}"
        );
    }
    let replacement = "\u{fffd}";
    assert!(
        events
            .iter()
            .any(|event| has_record(event, |record| matches!(record,
        Record::Text { id, text: value } if *id == text && value == replacement)))
    );
    assert!(events.iter().any(|event| has_record(event, |record| matches!(record,
        Record::Attr { id, name, value: Some(value) } if *id == host && name == "data-invalid" && value == replacement))));
    assert!(events.iter().any(|event| has_record(event, |record| matches!(record,
        Record::Prop { id, properties } if *id == input && properties.value.as_deref() == Some(replacement)))));
    let fresh = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let by_id = |id| fresh.nodes.iter().find(|node| node.id == id).unwrap();
    assert_eq!(element(&fresh, "deepest"), deepest);
    assert_eq!(by_id(text).text.as_deref(), Some(replacement));
    assert_eq!(by_id(host).attrs["data-invalid"], replacement);
    assert_eq!(by_id(input).properties.value.as_deref(), Some(replacement));
    assert_eq!(fresh.title, replacement);
}

#[test]
fn plain_late_shadow_and_delayed_custom_definition_and_reinsertion() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page) = open_fixture(
        "<div id=plain></div><div id=closed></div><x-delayed></x-delayed><x-reinsert id=again></x-reinsert>
         <script>customElements.define('x-reinsert', class extends HTMLElement {});</script>",
    );
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let closed = element(&dump, "closed");
    let includes = |events: &[MirrorEvent], expected: &str| {
        events.iter().any(|event| {
            has_record(event, |record| {
                matches!(record, Record::Children { added, .. } if added.iter().any(|tree|
            tree.nodes.iter().any(|node| node.text.as_deref() == Some(expected))))
                    || matches!(record, Record::Text { text, .. } if text == expected)
            })
        })
    };
    eval(
        &mut conn,
        &page.session_id,
        r#"
        document.querySelector('#plain').attachShadow({mode:'open'}).textContent='plain';
        document.querySelector('#closed').attachShadow({mode:'closed'}).textContent='hidden';
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    assert!(includes(
        &mirror.pump(&mut conn, deadline()).unwrap(),
        "plain"
    ));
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
        "document.querySelector('#plain').shadowRoot.firstChild.data='continued'",
    );
    pump_until(&mut mirror, &mut conn, |events| {
        includes(events, "continued")
    });

    thread::sleep(Duration::from_millis(1_150));
    eval(
        &mut conn,
        &page.session_id,
        r#"
        customElements.define('x-delayed', class extends HTMLElement {
            constructor() { super(); this.attachShadow({mode:'open'}).textContent='defined late'; }
        });
        const again = document.querySelector('#again');
        again.remove(); document.body.append(again);
        setTimeout(() => { again.attachShadow({mode:'open'}).textContent='reinserted'; }, 100);
    "#,
    );
    pump_until(&mut mirror, &mut conn, |events| {
        includes(events, "defined late") && includes(events, "reinserted")
    });
    eval(
        &mut conn,
        &page.session_id,
        r#"
        const el = document.body.appendChild(document.createElement('x-once'));
        customElements.define('x-once', class extends HTMLElement {
            constructor() { super(); this.attachShadow({mode:'open'}).textContent='just once'; }
        });
    "#,
    );
    mirror
        .flush(&mut conn, &page.target_id, deadline())
        .unwrap();
    let events = mirror.pump(&mut conn, deadline()).unwrap();
    let occurrences = events
        .iter()
        .filter_map(|event| match &event.kind {
            MirrorEventKind::Batch(batch) => Some(batch.records.iter()),
            _ => None,
        })
        .flatten()
        .filter(|record| {
            matches!(record, Record::Children { added, .. } if added.iter().any(|tree|
        tree.nodes.iter().any(|node| node.text.as_deref() == Some("just once"))))
        })
        .count();
    assert_eq!(occurrences, 1, "{events:?}");
}

#[test]
fn multiple_selection_tracks_changes_beyond_the_first_option() {
    if !live() {
        return;
    }
    let (_chrome, mut conn, page) = open_fixture(
        "<select multiple id=multi><option selected>one</option><option>two</option></select>",
    );
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let select = element(&dump, "multi");
    let properties = &dump
        .nodes
        .iter()
        .find(|node| node.id == select)
        .unwrap()
        .properties;
    assert_eq!(properties.selected_indexes.as_deref(), Some([0].as_slice()));
    eval(
        &mut conn,
        &page.session_id,
        "document.querySelector('select').options[1].selected = true",
    );
    pump_until(&mut mirror, &mut conn, |events| {
        events.iter().any(|event| has_record(event, |record|
        matches!(record, Record::Prop { id, properties } if *id == select && properties.selected_index == Some(0)
            && properties.selected_indexes.as_deref() == Some([0, 1].as_slice()))))
    });
}

#[test]
fn uninstall_releases_paused_children_and_unhooks_the_page() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/blank", "<title>Outer</title>"),
        ("/frame", "<title>Child</title>"),
    ]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/blank"));
    let mirror = observer(&mut conn, &page);
    let frame = mirror.frames().next().unwrap().clone();
    eval(
        &mut conn,
        &page.session_id,
        &format!(
            "const late = document.createElement('iframe'); late.src = 'http://localhost:{port}/frame'; document.body.append(late);"
        ),
    );
    let attachment = conn
        .wait_for_event(
            |event| {
                event.method == "Target.attachedToTarget"
                    && event.session_id.as_deref() == Some(&page.session_id)
                    && event.params["waitingForDebugger"] == true
            },
            deadline(),
        )
        .unwrap();
    let target = attachment.params["targetInfo"]["targetId"]
        .as_str()
        .unwrap();
    let snapshot = snapshot_page(&mut conn, &page, deadline()).unwrap();
    assert!(
        snapshot
            .skipped_frames
            .iter()
            .any(|frame| frame.frame_id == target && frame.out_of_process)
    );
    assert!(
        !conn
            .take_events()
            .iter()
            .any(|event| event.method == "Target.attachedToTarget"
                && event.session_id.as_deref() == Some(&page.session_id))
    );
    mirror.uninstall(&mut conn, deadline()).unwrap();
    assert!(!conn.has_binding_session(&page.session_id));
    let reply = conn
        .call(
            "Runtime.evaluate",
            json!({
                "expression": "typeof globalThis[Symbol.for('tabref.mirror.v1')]",
                "contextId": frame.context_id, "returnByValue":true,
            }),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    assert_eq!(reply["result"]["value"], "undefined");
    navigate(
        &mut conn,
        &page,
        &format!("http://127.0.0.1:{port}/frame"),
        deadline(),
    )
    .unwrap();
    conn.poll_pending(deadline()).unwrap();
    assert!(
        !conn
            .take_events()
            .iter()
            .any(|event| event.method == "Runtime.bindingCalled")
    );
}
