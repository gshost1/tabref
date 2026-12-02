use super::*;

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
