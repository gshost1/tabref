use std::collections::HashSet;

use super::*;
use common::Replay;

#[test]
fn connected_callback_moves_new_light_children_into_a_fresh_root() {
    check_replay(
        "",
        "customElements.define('x-wrap', class extends HTMLElement {
             connectedCallback() { this.attachShadow({mode:'open'}).append(...this.childNodes); }
         });
         s.innerHTML = '<x-wrap><span>a</span></x-wrap>';",
        true,
    );
}

#[test]
fn flush_moves_a_live_node_into_a_fresh_root_after_removal() {
    check_replay(
        "<p id=d>existing</p>",
        "const h = document.createElement('div');
         s.append(h);
         h.attachShadow({mode:'open'}).append(d);",
        true,
    );
}

#[test]
fn timer_moves_a_live_node_with_its_shadow_into_a_fresh_root_after_removal() {
    check_replay(
        "<div id=x></div><script>x.attachShadow({mode:'open'}).innerHTML = '<b>existing</b>';</script>",
        "const h = document.createElement('div');
         s.append(h);
         h.attachShadow({mode:'open'}).append(x);",
        false,
    );
}

fn check_replay(before: &str, mutation: &str, flush: bool) {
    if !live() {
        return;
    }
    let port = serve(&[("/", &format!("<section id=s></section>{before}"))]);
    let chrome = launch();
    let mut conn = connect_to(&chrome);
    let page = open_tab(&mut conn, &format!("http://127.0.0.1:{port}/"));
    let mut mirror = observer(&mut conn, &page);
    let dump = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    let mut replay = Replay::from_dump(&dump);
    mirror.pump(&mut conn, deadline()).unwrap();
    eval(&mut conn, &page.session_id, mutation);
    if flush {
        mirror
            .flush(&mut conn, &page.target_id, deadline())
            .unwrap();
    }
    let events = pump_until(&mut mirror, &mut conn, |events| {
        events.iter().any(|event| {
            has_record(event, |record| {
                matches!(record,
            Record::Children { added, .. } if added.iter().any(|tree|
                tree.nodes.iter().any(|node| node.k == tabref_page::mirror::NodeKind::Shadow)))
            })
        })
    });
    for event in events {
        let MirrorEventKind::Batch(batch) = event.kind else {
            panic!("unexpected event: {event:?}");
        };
        for record in batch.records {
            if let Record::Children { added, .. } = &record {
                let live = replay.reached();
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
            replay.apply(&record);
        }
    }
    let fresh = mirror
        .dump(&mut conn, &page.target_id, None, deadline())
        .unwrap();
    replay.assert_matches(&fresh);
    assert!(mirror.pump(&mut conn, deadline()).unwrap().is_empty());
}
