use tabref_core::contract::{
    ActOptions, Action, Engine, EngineConfig, PageModel, RefusalCode, Target,
};
use tabref_page::engine::{LegacyEngine, MirrorEngine};

use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

fn refs(model: &PageModel) -> Vec<(&str, Option<&str>)> {
    model
        .ref_order
        .iter()
        .map(|node| (node.role.as_str(), node.name.as_deref()))
        .collect()
}

const TYPES: [&str; 5] = ["date", "datetime-local", "month", "week", "time"];

#[test]
fn native_inputs_expose_the_same_refs_in_legacy_order() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<main><label>Publish at <input id=control type=date></label><button>Next</button></main>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    for kind in TYPES.into_iter().chain(["combobox"]) {
        let html = if kind == "combobox" {
            "<label for=control>Category</label><input id=control role=combobox aria-expanded=false value=Security>".to_owned()
        } else {
            format!("<label>Publish at <input id=control type={kind}></label>")
        };
        if kind != "date" {
            eval(
                &mut command,
                &page.session_id,
                &format!(
                    "document.querySelector('main').innerHTML = `{html}<button>Next</button>`"
                ),
            );
        }
        let expected = legacy
            .look(&page.target_id, None, None, deadline())
            .unwrap()
            .model;
        let actual = mirror
            .look(&page.target_id, None, None, deadline())
            .unwrap()
            .model;
        let role = if kind == "combobox" {
            "statictext"
        } else {
            "incrementor"
        };
        assert!(refs(&expected).iter().any(|(r, _)| *r == role), "{kind}");
        assert_eq!(refs(&actual), refs(&expected), "{kind}");
        for (old, new) in expected.ref_order.iter().zip(&actual.ref_order) {
            if !matches!(
                new.role.as_str(),
                "group" | "statictext" | "incrementor" | "button"
            ) {
                continue;
            }
            assert_eq!(
                mirror.resolve(&page.target_id, &Target::Id(new.id), None, deadline()),
                Ok(new.id),
                "{kind} {new:?}"
            );
            if new.role == role {
                assert_eq!(
                    mirror
                        .read_element(&page.target_id, new.id, deadline())
                        .unwrap(),
                    legacy
                        .read_element(&page.target_id, old.id, deadline())
                        .unwrap(),
                    "{kind} {new:?}"
                );
            }
            if new.role == "incrementor" {
                for action in [
                    Action::Fill { text: "12".into() },
                    Action::Type { text: "12".into() },
                ] {
                    let expected = legacy
                        .act(
                            &page.target_id,
                            Target::Id(old.id),
                            action.clone(),
                            ActOptions::default(),
                            deadline(),
                        )
                        .unwrap_err();
                    let actual = mirror
                        .act(
                            &page.target_id,
                            Target::Id(new.id),
                            action,
                            ActOptions::default(),
                            deadline(),
                        )
                        .unwrap_err();
                    assert_eq!(expected.code, RefusalCode::TargetKind);
                    assert_eq!(actual.code, expected.code, "{kind} {new:?}");
                    assert_eq!(actual.details, expected.details, "{kind} {new:?}");
                    assert_eq!(actual.candidates, vec![new.id], "{kind} {new:?}");
                }
            }
        }
        let last = actual.ref_order.iter().find(|r| r.role == role).unwrap().id;
        if kind == "combobox" {
            eval(
                &mut command,
                &page.session_id,
                "document.querySelector('#control').value = 'Product'",
            );
            let updated = mirror
                .look(&page.target_id, None, None, deadline())
                .unwrap()
                .model;
            let legacy_updated = legacy
                .look(&page.target_id, None, None, deadline())
                .unwrap()
                .model;
            assert_eq!(refs(&updated), refs(&legacy_updated));
            assert!(
                updated
                    .ref_order
                    .iter()
                    .any(|entry| entry.name.as_deref() == Some("Product"))
            );
        }
        eval(
            &mut command,
            &page.session_id,
            "document.querySelector('main').replaceChildren()",
        );
        mirror
            .look(&page.target_id, None, None, deadline())
            .unwrap();
        assert_eq!(
            mirror
                .resolve(&page.target_id, &Target::Id(last), None, deadline())
                .unwrap_err()
                .code,
            RefusalCode::CdpNodeGone
        );
    }
    mirror.shutdown(deadline());
}
