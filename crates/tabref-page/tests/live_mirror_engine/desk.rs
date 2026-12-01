use tabref_core::contract::{
    ActOptions, Action, Block, BlockKind, Delivery, Engine, EngineConfig, Item, Locator, Since,
    Target, apply,
};
use tabref_page::engine::{LegacyEngine, MirrorEngine};

use super::fixtures::visible;
use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

fn has_frame_label(block: &Block, expected: &str) -> bool {
    (block.kind == BlockKind::Frame && block.label.as_deref() == Some(expected))
        || block.items.iter().any(|item| match item {
            Item::Block(child) => has_frame_label(child, expected),
            _ => false,
        })
}

#[test]
fn iframe_form_navigation_is_published_in_the_action_delta() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<iframe src='/form'></iframe>"),
        (
            "/form",
            "<form action='/sent' method=post><label>Message <textarea name=body></textarea></label><button>Submit</button></form>",
        ),
        ("/sent", "<p role=status>Update sent.</p>"),
    ]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let initial = mirror.look(tab, None, None, deadline()).unwrap().model;
    let message = initial
        .ref_order
        .iter()
        .find(|entry| entry.name.as_deref() == Some("Message"))
        .unwrap()
        .id;
    mirror
        .act(
            tab,
            Target::Id(message),
            Action::Fill {
                text: "Reply before submit".into(),
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    let before = mirror.look(tab, None, None, deadline()).unwrap().model;
    let submit = before
        .ref_order
        .iter()
        .find(|entry| entry.name.as_deref() == Some("Submit"))
        .unwrap()
        .id;
    let outcome = mirror
        .act(
            tab,
            Target::Id(submit),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(
        matches!(outcome.delivery, Delivery::Delivered { .. }),
        "{outcome:?}"
    );
    let Since::Changes(delta) = outcome.changes else {
        panic!("missing action delta: {outcome:?}");
    };
    let after = apply(&before, &delta).unwrap();
    assert!(visible(&after.body, "Update sent."), "{after:?}");
    mirror.shutdown(deadline());
}

#[test]
fn replacing_a_submitted_form_and_opening_a_modal_preserves_delivery() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/top",
            r#"<form onsubmit="event.preventDefault(); this.replaceWith(document.createElement('section')); document.querySelector('dialog').showModal()">
                <button>Submit</button></form><dialog><h2>Update sent</h2><button>Dismiss</button></dialog>"#,
        ),
        ("/frame", "<iframe title='Composer' src='/form'></iframe>"),
        (
            "/form",
            "<form action='/sent' method=post><button>Submit</button></form>",
        ),
        (
            "/sent",
            "<dialog><h2>Update sent</h2><button>Dismiss</button></dialog><script>document.querySelector('dialog').showModal()</script>",
        ),
    ]);
    let chrome = launch();
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    for (name, engine, iterations) in [
        ("mirror", &mut mirror as &mut dyn Engine, 20),
        ("legacy", &mut legacy as &mut dyn Engine, 1),
    ] {
        for iteration in 0..iterations {
            for path in ["/top", "/frame"] {
                let url = format!("http://127.0.0.1:{port}{path}");
                let tab = engine.open(&url, false, deadline()).unwrap().tab;
                let outcome = engine
                    .act(
                        &tab,
                        Target::Locate(Locator {
                            name: Some("Submit".to_owned()),
                            ..Locator::default()
                        }),
                        Action::Click { count: 1 },
                        ActOptions::default(),
                        deadline(),
                    )
                    .unwrap_or_else(|e| panic!("{name} {path} iteration {iteration}: {e:?}"));
                assert!(
                    matches!(outcome.delivery, Delivery::Delivered { .. })
                        && !format!("{outcome:?}").contains("cdp_protocol_error"),
                    "{name} {path} iteration {iteration}: {outcome:?}"
                );
                let look = engine.look(&tab, None, None, deadline()).unwrap();
                assert!(
                    visible(&look.model.body, "Update sent")
                        || visible(&look.model.dialogs, "Update sent"),
                    "{name} {path} iteration {iteration}: {look:?}"
                );
            }
        }
    }
    mirror.shutdown(deadline());
}

#[test]
fn modal_has_only_dialog_refs_and_keeps_frame_dom_fallback_names() {
    if !live() {
        return;
    }
    let port = serve(&[
        (
            "/",
            "<a href='/'>Background</a><iframe src='/form'></iframe><dialog><h2 hidden>Hidden</h2><div hidden><h2>Old</h2></div><h2>Ticket <em>status</em></h2><button>Dismiss</button></dialog>",
        ),
        ("/form", "<label>Message <input name='body'></label>"),
    ]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let before = mirror.look(tab, None, None, deadline()).unwrap().model;
    assert!(
        before
            .ref_order
            .iter()
            .any(|entry| entry.name.as_deref() == Some("Message"))
    );
    eval(
        &mut command,
        &page.session_id,
        "document.querySelector('dialog').showModal()",
    );
    let mut connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    for reader in [&mut legacy as &mut dyn Engine, &mut mirror] {
        let open = reader.look(tab, None, None, deadline()).unwrap().model;
        let refs: Vec<_> = open
            .ref_order
            .iter()
            .filter_map(|entry| entry.name.as_deref())
            .collect();
        assert_eq!(refs, ["Dismiss"]);
        assert!(has_frame_label(&open.body, &format!("127.0.0.1:{port}")));
        assert!(visible(&open.body, "body"));
        assert!(visible(&open.dialogs, "Dismiss"));
        let [Item::Block(dialog)] = open.dialogs.items.as_slice() else {
            panic!("expected one dialog: {:?}", open.dialogs);
        };
        assert_eq!(dialog.label.as_deref(), Some("Ticket status"));
    }
    eval(
        &mut command,
        &page.session_id,
        "document.querySelector('dialog').close()",
    );
    let closed = mirror.look(tab, None, None, deadline()).unwrap().model;
    assert!(
        closed
            .ref_order
            .iter()
            .any(|entry| entry.name.as_deref() == Some("Message"))
    );
    mirror.shutdown(deadline());
}
