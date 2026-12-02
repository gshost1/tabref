use super::*;

#[test]
fn look_coverage_skips_sweeping_until_the_page_changes() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<style></style><p id=probe>Probe</p>")]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut conn, &page);
    let frame = mirror.frames().next().unwrap().clone();
    let dump = mirror
        .dump(&mut conn, &frame.frame_id, None, deadline())
        .unwrap();
    mirror
        .facts(
            &mut conn,
            &frame.frame_id,
            &[element(&dump, "probe")],
            deadline(),
        )
        .unwrap();
    let check = |conn: &mut CdpConnection| {
        conn.call(
            "Runtime.evaluate",
            json!({
                "contextId": frame.context_id,
                "expression": "globalThis[Symbol.for('tabref.mirror.v1')].lookCoverage()",
                "returnByValue": true,
            }),
            Some(&frame.session_id),
            deadline(),
        )
        .unwrap()["result"]["value"]
            .clone()
    };
    assert_eq!(check(&mut conn)[2], true);
    assert_eq!(check(&mut conn), json!([dump.seq, 0, false]));
    eval(
        &mut conn,
        &page.session_id,
        "document.styleSheets[0].insertRule('#probe {display:none}')",
    );
    assert_eq!(check(&mut conn), json!([dump.seq + 1, 0, true]));
    assert_eq!(check(&mut conn), json!([dump.seq + 1, 0, false]));
}
