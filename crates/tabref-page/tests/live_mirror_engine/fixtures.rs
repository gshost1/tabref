use std::time::Instant;

use serde_json::json;
use tabref_core::contract::{Block, BlockKind, Engine, EngineConfig, Item, Since, apply};
use tabref_page::{
    engine::{LegacyEngine, MirrorEngine},
    mirror::Mirror,
};

use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

pub(super) fn visible(block: &Block, text: &str) -> bool {
    block.items.iter().any(|item| match item {
        Item::Text { text: value, .. } => value.contains(text),
        Item::Control(control) => control.name.contains(text),
        Item::Block(child) => visible(child, text),
        Item::Break { .. } => false,
    })
}

#[test]
fn combines_same_origin_oopif_and_shadow_with_dialog_overlay() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/",
            "<title>Outer</title><p>outer text</p><section><button>Before</button></section><iframe src='/same'></iframe><div id='open'></div><div id='closed'></div><dialog open role='alertdialog' aria-label='Alert'><p>dialog text</p></dialog><button>After</button><script>document.querySelector('#open').attachShadow({mode:'open'}).innerHTML='<p>open text</p>'; document.querySelector('#closed').attachShadow({mode:'closed'}).innerHTML='<p>closed text</p>';</script>",
        ),
        (
            "/same",
            "<p>same origin text</p><button>Same button</button>",
        ),
        (
            "/cross",
            "<p>cross origin text</p><button>Cross button</button>",
        ),
    ]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let tab = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    eval(
        &mut command,
        &tab.session_id,
        &format!(
            "new Promise(ok => {{const frame = document.createElement('iframe'); frame.onload = () => ok(true); frame.src='http://localhost:{port}/cross'; document.body.insertBefore(frame, document.querySelector('body > button'))}})"
        ),
    );
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let compact = engine
        .look(&tab.target_id, None, None, deadline())
        .unwrap()
        .model;
    assert!(!visible(&compact.body, "cross origin text"));
    assert_eq!(compact.frames.stats.cross_origin, 1);
    assert!(
        compact
            .ref_order
            .iter()
            .any(|entry| entry.name.as_deref() == Some("Cross button"))
    );
    eval(
        &mut command,
        &tab.session_id,
        r#"document.querySelector('iframe[src*="localhost"]').style.cssText = 'width:80vw;height:50vh'"#,
    );
    let model = engine
        .look(&tab.target_id, None, None, deadline())
        .unwrap()
        .model;
    for expected in [
        "outer text",
        "same origin text",
        "cross origin text",
        "open text",
    ] {
        assert!(
            visible(&model.body, expected),
            "missing {expected}: {:?}",
            model.body
        );
    }
    assert!(!visible(&model.body, "closed text"));
    assert!(visible(&model.dialogs, "dialog text"));
    assert!(
        model
            .dialogs
            .items
            .iter()
            .any(|item| matches!(item, Item::Block(block) if block.kind == BlockKind::AlertDialog))
    );
    assert_eq!(model.frames.stats.shown, 2);
    assert_eq!(
        model
            .ref_order
            .iter()
            .filter_map(|entry| entry.name.as_deref())
            .collect::<Vec<_>>(),
        ["Before", "Same button", "Cross button", "After"],
    );
    engine.shutdown(deadline());

    let mut observer = Mirror::install(&mut command, &tab, deadline()).unwrap();
    let mut child = None;
    let until = deadline();
    while child.is_none() {
        observer.pump(&mut command, until).unwrap();
        child = observer
            .frames()
            .find(|frame| frame.session_id != tab.session_id)
            .cloned();
        assert!(!until.is_expired(), "expected OOPIF session");
    }
    let child = child.unwrap();
    let baseline = observer
        .dump(&mut command, &child.frame_id, None, deadline())
        .unwrap();
    let button = baseline
        .nodes
        .iter()
        .find(|node| node.tag.as_deref() == Some("button"))
        .unwrap()
        .id;
    let mut lookup_ms = Vec::new();
    let mut partial_ms = Vec::new();
    for _ in 0..21 {
        let start = Instant::now();
        let object = observer
            .node_object(&mut command, &child.frame_id, button, deadline())
            .unwrap()
            .unwrap();
        lookup_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        command
            .call(
                "Runtime.releaseObject",
                json!({"objectId":object.object_id}),
                Some(&child.session_id),
                deadline(),
            )
            .unwrap();
        let start = Instant::now();
        let reply = command
            .call(
                "Accessibility.getPartialAXTree",
                json!({"backendNodeId":object.backend_node_id,"fetchRelatives":false}),
                Some(&child.session_id),
                deadline(),
            )
            .unwrap();
        partial_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(reply["nodes"][0]["name"]["value"], "Cross button");
    }
    lookup_ms.sort_by(f64::total_cmp);
    partial_ms.sort_by(f64::total_cmp);
    eprintln!(
        "OOPIF median ms (n=21): uncached backend lookup={:.2}, partial AX={:.2}",
        lookup_ms[10], partial_ms[10]
    );
    observer.uninstall(&mut command, deadline()).unwrap();
}

#[test]
fn rows_below_changes_on_scroll_without_dom_mutation() {
    if !live() {
        return;
    }
    fn counts(block: &Block, out: &mut Vec<Option<u32>>) {
        if matches!(block.kind, BlockKind::List | BlockKind::Table) {
            out.push(block.rows_below);
        }
        for item in &block.items {
            if let Item::Block(child) = item {
                counts(child, out);
            }
        }
    }
    let port = serve(&[(
        "/",
        "<style>ul,.table{height:40px;overflow:auto;margin:0} li,tr{height:20px} table{border-spacing:0}</style><ul id='list'><li>A</li><li>B</li><li>C</li><li>D</li></ul><ul aria-rowcount='90'><li>E</li><li>F</li><li>G</li></ul><div class='table'><table><tr><td>H</td></tr><tr><td>I</td></tr><tr><td>J</td></tr></table></div>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let tab = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let first = engine
        .look(&tab.target_id, None, None, deadline())
        .unwrap()
        .model;
    let mut before = vec![];
    counts(&first.body, &mut before);
    assert_eq!(before, [Some(2), None, Some(1)]);
    eval(
        &mut command,
        &tab.session_id,
        "document.querySelector('#list').scrollTop = 20",
    );
    let after = engine
        .look(&tab.target_id, None, Some(first.version), deadline())
        .unwrap();
    let mut next = vec![];
    counts(&after.model.body, &mut next);
    assert_eq!(next, [Some(1), None, Some(1)]);
    let Some(Since::Changes(set)) = after.since else {
        panic!("expected a scroll delta")
    };
    assert_eq!(apply(&first, &set).unwrap(), after.model);
    engine.shutdown(deadline());
}

#[test]
fn recorded_ticker_ranges_apply_to_models() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<main><p>seed</p><button>Toggle</button></main>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let tab = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut samples = vec![
        engine
            .look(&tab.target_id, None, None, deadline())
            .unwrap()
            .model,
    ];
    let mut seed = 0x4821_11ba_u32;
    for step in 0..24 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let mutation = match seed % 4 {
            0 => format!("document.querySelector('p').firstChild.data='tick {step}'"),
            1 => format!("document.querySelector('main').insertAdjacentHTML('beforeend','<p>entry {step}</p>')"),
            2 => format!("document.querySelector('button').firstChild.data='toggle {step}'"),
            _ => "if (document.querySelectorAll('p').length > 1) document.querySelector('p:last-child').remove()".into(),
        };
        eval(&mut command, &tab.session_id, &mutation);
        let model = engine
            .look(&tab.target_id, None, None, deadline())
            .unwrap()
            .model;
        for previous in &samples {
            let Since::Changes(changes) = engine
                .changes_since(&tab.target_id, previous.version)
                .unwrap()
            else {
                panic!("version {} expired unexpectedly", previous.version);
            };
            let recorded = serde_json::to_vec(&changes).unwrap();
            assert_eq!(
                apply(previous, &serde_json::from_slice(&recorded).unwrap()).unwrap(),
                model
            );
        }
        samples.push(model);
    }
    if let Some(dir) = std::env::var_os("TABREF_ENGINE_RECORD").map(std::path::PathBuf::from) {
        for (before, after) in samples.iter().zip(samples.iter().skip(1)) {
            if before.version == after.version {
                continue;
            }
            let saved_before = serde_json::from_slice(
                &std::fs::read(dir.join(format!("model-{}.json", before.version))).unwrap(),
            )
            .unwrap();
            let saved_after = serde_json::from_slice(
                &std::fs::read(dir.join(format!("model-{}.json", after.version))).unwrap(),
            )
            .unwrap();
            let saved_changes = serde_json::from_slice(
                &std::fs::read(
                    dir.join(format!("changes-{}-{}.json", before.version, after.version)),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(&saved_before, before);
            assert_eq!(&saved_after, after);
            assert_eq!(apply(&saved_before, &saved_changes).unwrap(), saved_after);
        }
    }
    engine.shutdown(deadline());
}

#[test]
fn measures_mirror_and_legacy_look_after_change_on_5k_elements() {
    measure_look(5_000);
}

#[test]
#[ignore = "20k-element performance measurement; run in isolation"]
fn measures_mirror_and_legacy_look_after_change_on_20k_elements() {
    if std::env::var_os("TABREF_MIRROR_VERIFY").is_none() {
        measure_look(20_000);
    }
}

fn measure_look(elements: usize) {
    if !live() {
        return;
    }
    let body = format!("<p id='tick'>seed</p>{}", "<p>row</p>".repeat(elements - 3));
    let port = serve(&[("/", &body)]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let mut legacy_connection = connect_to(&chrome);
    let tab = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut legacy = LegacyEngine::new(&mut legacy_connection, EngineConfig::default(), None);
    let mut engine = MirrorEngine::new(
        connect_to(&chrome),
        EngineConfig {
            node_budget_per_frame: elements * 2 + 4,
            ..EngineConfig::default()
        },
    );
    engine.look(&tab.target_id, None, None, deadline()).unwrap();
    legacy.look(&tab.target_id, None, None, deadline()).unwrap();
    let mut mirror_ms = Vec::new();
    let mut legacy_ms = Vec::new();
    for n in 0..7 {
        let label = format!("tick {n}");
        eval(
            &mut command,
            &tab.session_id,
            &format!("document.querySelector('#tick').firstChild.data='{label}'"),
        );
        let start = Instant::now();
        let model = engine
            .look(&tab.target_id, None, None, deadline())
            .unwrap()
            .model;
        mirror_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(visible(&model.body, &label));
        let start = Instant::now();
        legacy.look(&tab.target_id, None, None, deadline()).unwrap();
        legacy_ms.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    mirror_ms.sort_by(f64::total_cmp);
    legacy_ms.sort_by(f64::total_cmp);
    eprintln!(
        "{}k-element in-process median ms (n=7): mirror={:.2} legacy={:.2}, verify={}",
        elements / 1_000,
        mirror_ms[3],
        legacy_ms[3],
        std::env::var_os("TABREF_MIRROR_VERIFY").is_some()
    );
    engine.shutdown(deadline());
    if std::env::var_os("TABREF_MIRROR_VERIFY").is_none() {
        measure_flush(elements, &mut command, &tab);
    }
}

fn measure_flush(
    elements: usize,
    conn: &mut tabref_cdp::CdpConnection,
    tab: &tabref_cdp::PageSession,
) {
    let mut observer = Mirror::install(conn, tab, deadline()).unwrap();
    let dump = observer
        .dump(conn, &tab.target_id, Some(elements * 2 + 4), deadline())
        .unwrap();
    let ids: Vec<_> = dump
        .nodes
        .iter()
        .filter(|node| node.tag.is_some())
        .map(|node| node.id)
        .collect();
    observer
        .facts(conn, &tab.target_id, &ids, deadline())
        .unwrap();
    let world = observer
        .frames()
        .find(|world| world.frame_id == tab.target_id)
        .unwrap();
    let reply = conn.call(
        "Runtime.evaluate",
        json!({
            "contextId": world.context_id, "returnByValue": true,
            "expression": "(() => { const observer = globalThis[Symbol.for('tabref.mirror.v1')]; return Array.from({length: 7}, (_, n) => { document.querySelector('#tick').firstChild.data = 'flush ' + n; const start = performance.now(); observer.flush(); return performance.now() - start; }); })()"
        }),
        Some(&world.session_id),
        deadline(),
    ).unwrap();
    let mut samples: Vec<f64> = serde_json::from_value(reply["result"]["value"].clone()).unwrap();
    samples.sort_by(f64::total_cmp);
    eprintln!(
        "{}k-element in-page flush median ms (n=7): {:.2}",
        elements / 1_000,
        samples[3]
    );
}
