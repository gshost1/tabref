use tabref_core::contract::{Block, Control, Engine, EngineConfig, Item, PageModel};
use tabref_page::engine::MirrorEngine;

use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

type Step<'a> = (&'a str, &'a dyn Fn(&PageModel));

#[test]
fn versions_belong_to_the_engine_instance() {
    if !live() {
        return;
    }
    let port = serve(&[("/", "<button>Keep</button>")]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut first = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut second = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    assert!(first.is_alive());
    let first_version = first
        .look(&page.target_id, None, None, deadline())
        .unwrap()
        .model
        .version;
    let second_version = second
        .look(&page.target_id, None, None, deadline())
        .unwrap()
        .model
        .version;
    assert_ne!(first_version, second_version);
    assert!(matches!(
        second
            .changes_since(&page.target_id, first_version)
            .unwrap(),
        tabref_core::contract::Since::Gone
    ));
    first.shutdown(deadline());
    second.shutdown(deadline());
}

fn check(html: &str, steps: &[Step<'_>]) {
    if !live() {
        return;
    }
    let port = serve(&[("/", html)]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    for (script, assert_model) in steps {
        eval(&mut command, &page.session_id, script);
        assert_model(
            &engine
                .look(&page.target_id, None, None, deadline())
                .unwrap()
                .model,
        );
    }
    engine.shutdown(deadline());
}

fn control(block: &Block) -> Option<&Control> {
    block.items.iter().find_map(|item| match item {
        Item::Control(control) => Some(control),
        Item::Block(block) => control(block),
        _ => None,
    })
}

fn text(block: &Block) -> String {
    block
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text { text, .. } => Some(text.clone()),
            Item::Block(child) => Some(text(child)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[path = "review_round2.rs"]
mod round2;
#[path = "visibility.rs"]
mod visibility;

#[test]
fn css_class_toggle() {
    check(
        "<style>.sub{display:none}.menu.open .sub{display:block}</style><div class=menu><p class=sub>Submenu</p></div>",
        &[
            ("true", &|model| {
                assert!(!text(&model.body).contains("Submenu"))
            }),
            (
                "document.querySelector('.menu').classList.add('open')",
                &|model| assert!(text(&model.body).contains("Submenu")),
            ),
            (
                "document.querySelector('.menu').classList.remove('open')",
                &|model| assert!(!text(&model.body).contains("Submenu")),
            ),
        ],
    );
}

#[test]
fn stylesheet_inject() {
    check(
        "<div><p class=x>Message</p></div>",
        &[
            ("true", &|model| {
                assert!(text(&model.body).contains("Message"))
            }),
            (
                "document.head.insertAdjacentHTML('beforeend', '<style>.x{display:none}</style>')",
                &|model| assert!(!text(&model.body).contains("Message")),
            ),
            (
                "document.querySelector('style').firstChild.data = '.x{display:block}'",
                &|model| assert!(text(&model.body).contains("Message")),
            ),
            ("document.querySelector('style').remove()", &|model| {
                assert!(text(&model.body).contains("Message"))
            }),
        ],
    );
}

#[test]
fn fieldset_disabled() {
    check(
        "<fieldset><button>Send</button></fieldset>",
        &[
            ("true", &|model| {
                assert!(
                    !control(&model.body)
                        .unwrap()
                        .states
                        .iter()
                        .any(|state| state == "disabled")
                )
            }),
            (
                "document.querySelector('fieldset').disabled = true",
                &|model| {
                    assert!(
                        control(&model.body)
                            .unwrap()
                            .states
                            .iter()
                            .any(|state| state == "disabled")
                    )
                },
            ),
            (
                "document.querySelector('fieldset').disabled = false",
                &|model| {
                    assert!(
                        !control(&model.body)
                            .unwrap()
                            .states
                            .iter()
                            .any(|state| state == "disabled")
                    )
                },
            ),
        ],
    );
}

#[test]
fn aria_hidden_ancestor() {
    check(
        "<section><p>Message <button>Send</button></p></section>",
        &[
            ("true", &|model| assert!(control(&model.body).is_some())),
            (
                "document.querySelector('section').setAttribute('aria-hidden', 'true')",
                &|model| {
                    assert!(control(&model.body).is_none());
                    assert!(model.ref_order.is_empty());
                    assert!(!text(&model.body).contains("Message"));
                },
            ),
            (
                "document.querySelector('section').removeAttribute('aria-hidden')",
                &|model| assert!(control(&model.body).is_some()),
            ),
        ],
    );
}

#[test]
fn implicit_label_rename() {
    check(
        "<label>Old name <input></label>",
        &[
            ("true", &|model| {
                assert_eq!(control(&model.body).unwrap().name, "Old name")
            }),
            (
                "document.querySelector('label').firstChild.data = 'New name '",
                &|model| assert_eq!(control(&model.body).unwrap().name, "New name"),
            ),
        ],
    );
}

#[test]
fn focus_and_blur() {
    check(
        "<button>Send</button>",
        &[
            ("true", &|model| {
                assert!(
                    !control(&model.body)
                        .unwrap()
                        .states
                        .iter()
                        .any(|state| state == "focused")
                )
            }),
            ("document.querySelector('button').focus()", &|model| {
                assert!(
                    control(&model.body)
                        .unwrap()
                        .states
                        .iter()
                        .any(|state| state == "focused")
                )
            }),
            ("document.activeElement.blur()", &|model| {
                assert!(
                    !control(&model.body)
                        .unwrap()
                        .states
                        .iter()
                        .any(|state| state == "focused")
                )
            }),
        ],
    );
}

#[test]
fn slots() {
    check(
        "<div id=h>slotted words<span slot=unused>not assigned</span></div><script>h.attachShadow({mode:'open'}).innerHTML='<p>shadow <slot></slot></p>'</script>",
        &[
            ("true", &|model| {
                let text = text(&model.body);
                assert!(text.contains("shadow slotted words"));
                assert!(!text.contains("not assigned"));
            }),
            ("h.firstChild.data = 'edited words'", &|model| {
                assert!(text(&model.body).contains("shadow edited words"))
            }),
            (
                "h.querySelector('span').removeAttribute('slot')",
                &|model| assert!(text(&model.body).contains("shadow edited wordsnot assigned")),
            ),
        ],
    );
}

#[test]
fn checkbox() {
    check(
        "<label><input type=checkbox>Consent</label>",
        &[
            ("true", &|model| {
                let checkbox = control(&model.body).unwrap();
                assert_eq!(checkbox.role, "checkbox");
                assert!(checkbox.value.is_none());
            }),
            ("document.querySelector('input').checked = true", &|model| {
                assert!(
                    control(&model.body)
                        .unwrap()
                        .states
                        .iter()
                        .any(|state| state == "checked")
                )
            }),
        ],
    );
}

#[test]
fn locator_and_search_return_reusable_ids() {
    use tabref_core::contract::{ActOptions, Action, Locator, Target};
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<button onclick='this.dataset.clicked=1'>Find me</button>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let hits = engine
        .search(tab, "Find me", Some("button"), deadline())
        .unwrap();
    let hit = hits.iter().find_map(|hit| hit.control.as_ref()).unwrap();
    let clicked = engine
        .act(
            tab,
            Target::Locate(Locator {
                role: Some("button".into()),
                name: Some("Find me".into()),
                ..Locator::default()
            }),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert_eq!(clicked.target, hit.id);
    let repeated = engine
        .act(
            tab,
            Target::Id(clicked.target),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert_eq!(repeated.target, hit.id);
    engine.shutdown(deadline());
}

#[test]
fn push_state_and_inline_text_runs() {
    check(
        "<p>one<span>two</span> three</p><button>Keep</button>",
        &[
            ("true", &|model| {
                assert_eq!(text(&model.body), "onetwo three");
                assert!(!control(&model.body).unwrap().stable.key.contains("/next"));
            }),
            ("history.pushState({}, '', '/next')", &|model| {
                assert!(model.url.ends_with("/next"));
                assert!(control(&model.body).unwrap().stable.key.contains("/next"));
            }),
        ],
    );
}
