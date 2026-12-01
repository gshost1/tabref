use super::{NodeId, PageModel, RefBook, ViewOptions, render_main, section_root};
use std::collections::HashMap;

const MAIN: &str = include_str!("../../../tests/golden/0.3/main-choice.json");
const ROOT: &str = include_str!("../../../tests/golden/0.3/root-control.json");

fn model(fixture: &str) -> PageModel {
    let mut fixture: serde_json::Value = serde_json::from_str(fixture).unwrap();
    serde_json::from_value(fixture["model"].take()).unwrap()
}

#[test]
fn see_text_main_and_ref_replay_the_existing_views() {
    let main = model(MAIN);
    let mut refs = RefBook::memory(&main.tab, 1, HashMap::new());
    let options = ViewOptions::default();
    assert_eq!(
        render_main(&main, None, &options, &mut refs).text,
        include_str!("../../../tests/golden/0.3/main-choice.txt")
    );

    let root = model(ROOT);
    let mapped = NodeId(root.body.items[1].id().0);
    let mut refs = RefBook::memory(
        &root.tab,
        4,
        HashMap::from([(root.tab.clone(), HashMap::from([(mapped, 3)]))]),
    );
    let id = refs.resolve(&root.tab, "e3").unwrap();
    assert_eq!(
        render_main(&root, Some(id), &options, &mut refs).text,
        include_str!("../../../tests/golden/0.3/root-control.txt")
    );
}

#[test]
fn see_text_section_uses_an_exact_unique_label() {
    let mut replay: serde_json::Value = serde_json::from_str(MAIN).unwrap();
    let body = &mut replay["model"]["body"]["items"];
    body[1]["block"]["label"] = serde_json::json!("Council");
    let model: PageModel = serde_json::from_value(replay["model"].clone()).unwrap();
    let mut refs = RefBook::memory(&model.tab, 1, HashMap::new());
    let root = section_root(&model, "Council").unwrap();
    let text = render_main(&model, Some(root), &ViewOptions::default(), &mut refs).text;
    assert!(text.contains("A longer report about the council decision."));
    assert!(!text.contains("An ad."));
    assert_eq!(
        section_root(&model, "council").unwrap_err().kind(),
        Some("locate_not_found")
    );

    replay["model"]["body"]["items"][0]["block"]["label"] = serde_json::json!("Council");
    let model: PageModel = serde_json::from_value(replay["model"].take()).unwrap();
    assert_eq!(
        section_root(&model, "Council").unwrap_err().kind(),
        Some("locate_ambiguous")
    );
}
