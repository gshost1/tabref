use std::collections::HashSet;
use std::time::Duration;

use super::*;
use common::Replay;

const PAGE: &str = "<section id=s></section><p id=d>existing <i>it</i></p><div id=x></div>\
    <div id=o></div><script>o.attachShadow({mode:'open'}).innerHTML='<span id=ob>in</span>';</script>";

const NEW_HOST_WITH_INNER_MUTATIONS: &str = "const h=document.createElement('div');s.append(h);\
    const r=h.attachShadow({mode:'open'});const c=document.createElement('span');r.append(c);\
    c.append('t0');c.setAttribute('a','1');c.firstChild.data='t1';r.append('raw');\
    r.firstChild.setAttribute('a','2');r.lastChild.data='raw2';";

fn scenarios() -> Vec<(&'static str, Vec<(&'static str, bool)>)> {
    vec![
        ("2a flush", vec![(NEW_HOST_WITH_INNER_MUTATIONS, true)]),
        ("2b timer", vec![(NEW_HOST_WITH_INNER_MUTATIONS, false)]),
        (
            "2c existing host late attach + inner mutations",
            vec![(
                "const r=x.attachShadow({mode:'open'});const c=document.createElement('span');r.append(c);\
             c.append('one');c.setAttribute('a','1');c.firstChild.data='two';r.append(document.createElement('b'));",
                true,
            )],
        ),
        (
            "2d G + mutate moved child in callback (flush)",
            vec![(
                "customElements.define('y-wrap', class extends HTMLElement { connectedCallback() {\
               const r=this.attachShadow({mode:'open'}); r.append(...this.childNodes);\
               const f=r.firstChild; f.setAttribute('k','v'); f.firstChild.data='changed';\
               f.append(document.createElement('u')); } });\
             s.innerHTML='<y-wrap><span>a</span>tail</y-wrap>';",
                true,
            )],
        ),
        (
            "2d' G + mutate after callback (timer)",
            vec![(
                "customElements.define('z-wrap', class extends HTMLElement { connectedCallback() {\
               this.attachShadow({mode:'open'}).append(...this.childNodes); } });\
             s.innerHTML='<z-wrap><span>a</span></z-wrap>';\
             const f=s.firstChild.shadowRoot.firstChild; f.setAttribute('z','1'); f.firstChild.data='b';\
             f.append(document.createElement('u'));",
                false,
            )],
        ),
        (
            "2e existing node moved into new root then mutated (flush)",
            vec![(
                "const h=document.createElement('div');s.append(h);h.attachShadow({mode:'open'}).append(d);\
             d.setAttribute('m','1');d.lastChild.remove();d.firstChild.data='moved';\
             d.append(document.createElement('em'));",
                true,
            )],
        ),
        (
            "2e' same, timer",
            vec![(
                "const h=document.createElement('div');s.append(h);h.attachShadow({mode:'open'}).append(d);\
             d.setAttribute('m','1');d.lastChild.remove();d.firstChild.data='moved';\
             d.append(document.createElement('em'));",
                false,
            )],
        ),
        (
            "3a host removed same drain, mutated detached, reinserted",
            vec![
                (
                    "window.hh=document.createElement('div');hh.attachShadow({mode:'open'}).innerHTML='<b>in</b>';\
              s.append(hh);hh.remove();",
                    true,
                ),
                (
                    "hh.shadowRoot.firstChild.setAttribute('q','1');hh.shadowRoot.append(document.createElement('i'));",
                    true,
                ),
                ("s.append(hh);", true),
            ],
        ),
        (
            "3a' timer",
            vec![
                (
                    "window.hh=document.createElement('div');hh.attachShadow({mode:'open'}).innerHTML='<b>in</b>';\
              s.append(hh);hh.remove();",
                    false,
                ),
                ("s.append(hh);", false),
                ("hh.shadowRoot.firstChild.setAttribute('q','1');", false),
            ],
        ),
        (
            "3d move live node into unannounced detached root, reinsert",
            vec![
                (
                    "window.hh=document.createElement('div');hh.attachShadow({mode:'open'}).innerHTML='<b>in</b>';\
              s.append(hh);hh.remove();",
                    true,
                ),
                ("hh.shadowRoot.append(d);", true),
                ("s.append(hh);", true),
            ],
        ),
        (
            "3b insert/remove/reinsert one task",
            vec![(
                "const h=document.createElement('div');h.attachShadow({mode:'open'}).innerHTML='<b>in</b>';\
             s.append(h);h.remove();x.append(h);h.shadowRoot.firstChild.setAttribute('q','1');",
                true,
            )],
        ),
        (
            "3c reinsert + mutate same task",
            vec![
                (
                    "window.hh=document.createElement('div');hh.attachShadow({mode:'open'}).innerHTML='<b>in</b>';\
              s.append(hh);hh.remove();",
                    true,
                ),
                (
                    "s.append(hh);hh.shadowRoot.firstChild.setAttribute('q','2');hh.shadowRoot.append(d);",
                    true,
                ),
            ],
        ),
        (
            "4a nested built detached",
            vec![(
                "const h=document.createElement('div');const r1=h.attachShadow({mode:'open'});\
             const h2=document.createElement('div');r1.append(h2);\
             h2.attachShadow({mode:'open'}).innerHTML='<em>deep</em>';s.append(h);",
                true,
            )],
        ),
        (
            "4b nested built after insert, timer",
            vec![(
                "const h=document.createElement('div');s.append(h);const r1=h.attachShadow({mode:'open'});\
             const h2=document.createElement('div');r1.append(h2);const r2=h2.attachShadow({mode:'open'});\
             r2.innerHTML='<em>deep</em>';r2.firstChild.setAttribute('e','1');r2.append(d);",
                false,
            )],
        ),
        (
            "4c host inside added subtree, flush",
            vec![(
                "const p=document.createElement('article');const h=document.createElement('div');p.append(h);\
             s.append(p);h.attachShadow({mode:'open'}).append(d);",
                true,
            )],
        ),
        (
            "4c' timer",
            vec![(
                "const p=document.createElement('article');const h=document.createElement('div');p.append(h);\
             s.append(p);h.attachShadow({mode:'open'}).append(d);",
                false,
            )],
        ),
        (
            "4d fresh root on existing host inside existing root",
            vec![(
                "o.shadowRoot.firstChild.attachShadow({mode:'open'}).append(x);",
                true,
            )],
        ),
        (
            "4e new host added into existing root, timer",
            vec![(
                "const h=document.createElement('div');o.shadowRoot.append(h);\
             h.attachShadow({mode:'open'}).append(d);",
                false,
            )],
        ),
        (
            "4f fresh host moved into another fresh root, timer",
            vec![(
                "const h1=document.createElement('div');s.append(h1);const r1=h1.attachShadow({mode:'open'});\
             const h2=document.createElement('div');s.append(h2);h2.attachShadow({mode:'open'}).append(d);\
             r1.append(h2);",
                false,
            )],
        ),
        (
            "4g existing host moved into fresh root, its root mutated after",
            vec![(
                "const h=document.createElement('div');s.append(h);h.attachShadow({mode:'open'}).append(o);\
             o.shadowRoot.firstChild.setAttribute('z','1');o.shadowRoot.append('more');",
                false,
            )],
        ),
    ]
}

#[test]
fn round8_fresh_root_scenarios() {
    if !live() {
        return;
    }
    let only = std::env::var("R8_ONLY").ok();
    let mut failures = Vec::new();
    for (name, steps) in scenarios() {
        if only.as_deref().is_some_and(|o| !name.starts_with(o)) {
            continue;
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(name, &steps)));
        match result {
            Ok(notes) => println!("== {name}: OK {notes}"),
            Err(e) => {
                let msg = e
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                println!("== {name}: FAIL {msg}");
                failures.push(name);
            }
        }
    }
    assert!(failures.is_empty(), "failed: {failures:?}");
}

fn run(name: &str, steps: &[(&str, bool)]) -> String {
    let port = serve(&[("/", PAGE)]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let mut replay = Replay::from_dump(&dump);
    mirror.pump(&mut conn, deadline()).unwrap();
    let mut notes = String::new();
    for (step, (js, flush)) in steps.iter().enumerate() {
        let js = format!(
            "{{const $=i=>document.getElementById(i);const s=$('s'),d=$('d'),x=$('x'),o=$('o');\n{js}\n}}"
        );
        eval(&mut conn, &page.session_id, &js);
        if *flush {
            mirror
                .flush(&mut conn, &page.target_id, deadline())
                .unwrap();
        }
        let mut events = Vec::new();
        for _ in 0..15 {
            events.extend(mirror.pump(&mut conn, deadline()).unwrap());
            std::thread::sleep(Duration::from_millis(30));
        }
        for event in events {
            let batch = match event.kind {
                MirrorEventKind::Batch(batch) => batch,
                other => panic!("{name} step {step}: unexpected event {other:?}"),
            };
            println!(
                "  [{name} #{step}] seq {} {}",
                batch.seq,
                serde_json::to_string(&batch.records).unwrap()
            );
            for record in &batch.records {
                let live = replay.reached();
                let detached = |id: &NodeId| !live.contains_key(id);
                match record {
                    Record::Children {
                        target,
                        added,
                        removed,
                        prev,
                    } => {
                        assert!(
                            *target == 0 || replay.nodes.contains_key(target),
                            "unknown target {target}"
                        );
                        if *target != 0 && detached(target) {
                            notes.push_str(&format!("[children on detached {target}]"));
                        }
                        for id in removed.iter().chain(prev.iter()) {
                            assert!(replay.nodes.contains_key(id), "unknown removed/prev {id}");
                        }
                        let mut ids = HashSet::new();
                        for node in added.iter().flat_map(|tree| &tree.nodes) {
                            assert!(ids.insert(node.id), "duplicate Added node {}", node.id);
                            assert!(
                                !live.contains_key(&node.id),
                                "Added node {} is live elsewhere",
                                node.id
                            );
                        }
                    }
                    Record::Attr { id, .. } | Record::Text { id, .. } | Record::Prop { id, .. } => {
                        assert!(
                            replay.nodes.contains_key(id),
                            "unknown id {id} in {record:?}"
                        );
                        if detached(id) {
                            notes.push_str(&format!("[edit on detached {id}]"));
                        }
                    }
                    Record::Facts { changed } => {
                        assert!(changed.iter().all(|fact| live.contains_key(&fact.0)));
                    }
                }
                replay.apply(record);
            }
        }
    }
    let fresh = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    replay.assert_matches(&fresh);
    let tail = mirror.pump(&mut conn, deadline()).unwrap();
    assert!(tail.is_empty(), "events after final dump: {tail:?}");
    notes
}
