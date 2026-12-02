use super::*;
use tabref_core::contract::{ActOptions, Action, Locator, NodeId, RefusalCode, Target, WaitFor};

#[test]
fn resolve_addresses_an_invalid_click_count_but_act_refuses_it() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button>Operate</button>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let tab = &page.target_id;
    let id = engine
        .look(tab, None, None, deadline())
        .unwrap()
        .model
        .ref_order[0]
        .id;
    let target = Target::Locate(Locator {
        name: Some("Operate".into()),
        ..Locator::default()
    });
    let action = Action::Click { count: 0 };
    assert_eq!(
        engine.resolve(tab, &target, Some(&action), deadline()),
        Ok(id)
    );
    let refusal = engine
        .act(tab, target, action, ActOptions::default(), deadline())
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::InvalidArgs);
    engine.shutdown(deadline());
}

#[test]
fn keeps_the_actual_empty_document_title() {
    check(
        "<p>Untitled page</p>",
        &[
            ("", &|model| assert!(model.title.is_empty())),
            ("document.title = 'Named'", &|model| {
                assert_eq!(model.title, "Named")
            }),
        ],
    );
}

#[test]
fn iframe_navigation_during_look() {
    if !live() {
        return;
    }
    let port = serve(&[
        ("/", "<p>Parent</p><iframe src='/child'></iframe>"),
        ("/child", "<p>Child</p>"),
    ]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let tab = &page.target_id;
    engine.look(tab, None, None, deadline()).unwrap();
    for i in 0..10 {
        eval(
            &mut command,
            &page.session_id,
            &format!("document.querySelector('iframe').src='/child?visit={i}'"),
        );
        let look = engine.look(tab, None, None, deadline()).unwrap();
        assert!(text(&look.model.body).contains("Parent"));
    }
    engine.shutdown(deadline());
}

#[test]
fn inert_content_and_form_control_remain_in_outline() {
    check(
        "<div><label>Wrap <input></label></div>",
        &[
            ("", &|model| {
                assert!(control(&model.body).unwrap().addressable)
            }),
            ("document.querySelector('div').inert=true", &|model| {
                assert!(text(&model.body).contains("Wrap"));
                let input = control(&model.body).unwrap();
                assert_eq!(input.role, "textfield");
                assert!(input.states.is_empty());
                assert!(!input.addressable);
            }),
            ("document.querySelector('div').inert=false", &|model| {
                assert!(control(&model.body).unwrap().addressable);
            }),
        ],
    );
}

#[test]
fn collapsed_control_state() {
    check(
        "<button aria-expanded=false>Menu</button>",
        &[
            ("", &|model| {
                assert_eq!(control(&model.body).unwrap().states, ["collapsed"])
            }),
            (
                "document.querySelector('button').setAttribute('aria-expanded','true')",
                &|model| {
                    assert_eq!(control(&model.body).unwrap().states, ["expanded"]);
                },
            ),
        ],
    );
}

#[test]
fn settled_errors_write_verify_lines() {
    let Some(path) = std::env::var_os("TABREF_MIRROR_VERIFY") else {
        return;
    };
    if !live() {
        return;
    }
    let port = serve(&[("/", "<p>Parent</p>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let tab = &page.target_id;
    let lines = || {
        std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .filter(|line| line["tab"] == *tab)
            .count()
    };
    engine.look(tab, None, None, deadline()).unwrap();
    let initial = lines();
    let id = NodeId(0);
    assert!(engine.look(tab, Some(id), None, deadline()).is_err());
    assert_eq!(lines(), initial + 1);
    assert!(
        engine
            .act(
                tab,
                Target::Id(id),
                Action::Click { count: 1 },
                ActOptions::default(),
                deadline()
            )
            .is_err()
    );
    assert_eq!(lines(), initial + 2);
    assert!(
        engine
            .wait(
                tab,
                WaitFor::Element {
                    target: Target::Id(id),
                    state: tabref_core::contract::ElementState::Visible
                },
                deadline()
            )
            .is_err()
    );
    assert_eq!(lines(), initial + 3);
    engine.shutdown(deadline());
}
