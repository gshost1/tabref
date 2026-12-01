use tabref_core::contract::{
    ActOptions, Action, Block, BlockKind, Delivery, Engine, EngineConfig, Item, RefusalCode, Target,
};
use tabref_page::{LegacyEngine, engine::MirrorEngine};

use crate::common::{connect_to, deadline, launch, live, open_tab, serve};

#[test]
fn table_cells_remain_blocks_with_nested_controls() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<table><tr><th scope='col'><button>Sort</button></th></tr><tr><td>Shipment</td></tr></table><fieldset><legend>Type</legend><button>Pick</button></fieldset>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    fn walk(block: &Block, entries: &mut Vec<String>) {
        if matches!(
            block.kind,
            BlockKind::HeaderCell | BlockKind::Cell | BlockKind::Paragraph
        ) {
            entries.push(format!("{:?}", block.kind));
        }
        for item in &block.items {
            match item {
                Item::Block(child) => walk(child, entries),
                Item::Control(control) => {
                    entries.push(format!("{}:{}", control.role, control.name))
                }
                Item::Text { text, .. } => entries.push(text.clone()),
                Item::Break { .. } => {}
            }
        }
    }
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut legacy_connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut legacy_connection, EngineConfig::default(), None);
    for reader in [&mut engine as &mut dyn Engine, &mut legacy] {
        let model = reader
            .look(&page.target_id, None, None, deadline())
            .unwrap()
            .model;
        let mut entries = vec![];
        walk(&model.body, &mut entries);
        assert_eq!(
            entries,
            [
                "HeaderCell",
                "button:Sort",
                "Cell",
                "Shipment",
                "Paragraph",
                "Type",
                "button:Pick"
            ]
        );
        assert!(model.ref_order.iter().any(|node| node.role == "cell"));
    }
    engine.shutdown(deadline());
}

#[test]
fn element_kind_refusals_and_plain_text_fill_match_legacy() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        "<button>Operate</button><label>Due <input type=date></label><label>Name <input type=text></label>",
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let mirror_model = mirror.look(tab, None, None, deadline()).unwrap().model;
    let legacy_model = legacy.look(tab, None, None, deadline()).unwrap().model;
    let file = std::env::current_exe().unwrap();
    for (name, action, verb, kind, expected) in [
        (
            "Operate",
            Action::SetChecked(true),
            "check",
            "a button",
            "a checkbox",
        ),
        (
            "Operate",
            Action::SetChecked(false),
            "uncheck",
            "a button",
            "a checkbox",
        ),
        (
            "Operate",
            Action::Upload { files: vec![file] },
            "upload",
            "a button",
            "a file input",
        ),
        (
            "Due",
            Action::Type { text: "1".into() },
            "type",
            "a date input",
            "a text field",
        ),
    ] {
        for (engine, model) in [
            (&mut mirror as &mut dyn Engine, &mirror_model),
            (&mut legacy, &legacy_model),
        ] {
            let id = model
                .ref_order
                .iter()
                .find(|node| {
                    node.name
                        .as_deref()
                        .is_some_and(|label| label.eq_ignore_ascii_case(name))
                })
                .map(|node| node.id)
                .unwrap_or_else(|| panic!("missing {name}: {:?}", model.body));
            let target = Target::Id(id);
            let id = engine
                .resolve(tab, &target, Some(&action), deadline())
                .unwrap_or_else(|error| panic!("{verb}: {error:?}"));
            let error = engine
                .act(
                    tab,
                    target.clone(),
                    action.clone(),
                    ActOptions::default(),
                    deadline(),
                )
                .unwrap_err();
            assert_eq!(error.code, RefusalCode::TargetKind, "{verb}: {error:?}");
            assert_eq!(error.candidates, [id], "{verb}: {error:?}");
            assert_eq!(
                error.details,
                serde_json::json!({
                    "kind":"target_kind", "verb":verb, "target_kind":kind, "expected":expected
                })
            );
        }
    }
    for (engine, model, text) in [
        (&mut mirror as &mut dyn Engine, &mirror_model, "Ada"),
        (&mut legacy, &legacy_model, "Grace"),
    ] {
        let id = model
            .ref_order
            .iter()
            .find(|node| node.name.as_deref() == Some("Name"))
            .unwrap()
            .id;
        let target = Target::Id(id);
        let fill = Action::Fill { text: text.into() };
        assert_eq!(
            engine.resolve(tab, &target, Some(&fill), deadline()),
            Ok(id)
        );
        let outcome = engine
            .act(tab, target, fill.clone(), ActOptions::default(), deadline())
            .unwrap();
        assert_eq!(outcome.delivery, Delivery::Delivered { verified: true });
    }
    mirror.shutdown(deadline());
}
