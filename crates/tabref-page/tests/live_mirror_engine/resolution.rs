use tabref_core::contract::{
    ActOptions, Action, Block, Engine, EngineConfig, Item, Locator, NodeId, PageModel, RefusalCode,
    ScrollTo, Target,
};
use tabref_page::{LegacyEngine, engine::MirrorEngine};

use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

#[test]
fn resolve_matches_address_refusals_and_skips_act_only_checks() {
    if !live() {
        return;
    }
    let port = serve(&[("/", include_str!("../conformance/live/actions.html"))]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut legacy_connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut legacy_connection, EngineConfig::default(), None);
    let locate = |name: &str| Locator {
        name: Some(name.into()),
        ..Locator::default()
    };
    let named = |name| Target::Locate(locate(name));
    let model = mirror.look(tab, None, None, deadline()).unwrap().model;
    let legacy_model = legacy.look(tab, None, None, deadline()).unwrap().model;
    let id = |model: &PageModel, name| {
        model
            .ref_order
            .iter()
            .find(|node| node.name.as_deref() == Some(name))
            .unwrap()
            .id
    };
    let ids = |name| (id(&model, name), id(&legacy_model, name));
    let (operate, legacy_operate) = ids("Operate");
    let click = Action::Click { count: 1 };
    for (name, action) in [
        ("Operate", None),
        ("Operate", Some(&click)),
        ("Disabled", None),
    ] {
        let (mirror_id, legacy_id) = ids(name);
        assert_eq!(
            mirror.resolve(tab, &named(name), action, deadline()),
            Ok(mirror_id)
        );
        assert_eq!(
            legacy.resolve(tab, &named(name), action, deadline()),
            Ok(legacy_id)
        );
    }
    for target in [Target::Page, Target::Css("#operate".into())] {
        let refusal = mirror.resolve(tab, &target, None, deadline()).unwrap_err();
        let mut legacy_refusal = legacy.resolve(tab, &target, None, deadline()).unwrap_err();
        legacy_refusal.legacy = None;
        assert_eq!(refusal, legacy_refusal);
        assert_eq!(refusal.code, RefusalCode::TargetKind);
        assert_eq!(refusal.details["verb"], "see");
    }

    let mut issuer = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let foreign = issuer
        .look(tab, None, None, deadline())
        .unwrap()
        .model
        .ref_order[0]
        .id;
    let assert_refusal = |mirror: &mut MirrorEngine,
                          legacy: &mut LegacyEngine<'_>,
                          target: Target,
                          legacy_target: &Target,
                          action: Action| {
        let actual = mirror
            .resolve(tab, &target, Some(&action), deadline())
            .unwrap_err();
        let legacy_refusal = legacy
            .resolve(tab, legacy_target, Some(&action), deadline())
            .expect_err(&format!(
                "LegacyEngine accepted {legacy_target:?} for {action:?}"
            ));
        assert_eq!(actual.code, legacy_refusal.code, "{target:?}");
        if !matches!(target, Target::Id(_)) {
            let mut expected = Vec::new();
            match &target {
                Target::Locate(_) => {
                    for candidate in legacy_refusal.details["candidates"]
                        .as_array()
                        .into_iter()
                        .flatten()
                    {
                        let node = model
                            .ref_order
                            .iter()
                            .find(|node| {
                                node.name.as_deref() == candidate["name"].as_str()
                                    && !expected.contains(&node.id)
                            })
                            .unwrap();
                        expected.push(node.id);
                    }
                }
                Target::Block(label) if legacy_refusal.code == RefusalCode::LocateAmbiguous => {
                    expected = blocks_with_label(&model.body, label);
                }
                _ => {}
            }
            assert_eq!(actual.candidates, expected, "{target:?}");
            let strip_candidate_ids = |mut details: serde_json::Value, ids: &[NodeId]| {
                if let Some(entries) = details
                    .get_mut("candidates")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    assert_eq!(entries.len(), ids.len());
                    for (entry, id) in entries.iter_mut().zip(ids) {
                        assert_eq!(entry["id"], serde_json::json!(id));
                        entry.as_object_mut().unwrap().remove("id");
                    }
                }
                details
            };
            assert_eq!(
                strip_candidate_ids(actual.details.clone(), &expected),
                strip_candidate_ids(legacy_refusal.details, &legacy_refusal.candidates),
                "{target:?}"
            );
        }
        let expected = mirror.act(
            tab,
            target.clone(),
            action.clone(),
            ActOptions::default(),
            deadline(),
        );
        assert_eq!(actual, expected.unwrap_err(), "{target:?} {action:?}");
    };
    let upload = Action::Upload { files: vec![] };
    let scroll = Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 });
    for (target, action) in [
        (Target::Id(foreign), click.clone()),
        (named("Nobody"), click.clone()),
        (named("Duplicate"), click.clone()),
        (
            Target::Locate(Locator {
                nth: Some(3),
                ..locate("Duplicate")
            }),
            click.clone(),
        ),
        (
            Target::Locate(Locator {
                scope: Some("Missing scope".into()),
                ..locate("Operate")
            }),
            click.clone(),
        ),
        (Target::Id(NodeId(0)), click.clone()),
        (Target::Css("[".into()), upload.clone()),
        (Target::Css("#no-match".into()), upload.clone()),
        (Target::Css("input[type=file]".into()), upload.clone()),
        (Target::Block("Missing".into()), scroll.clone()),
        (Target::Block("Duplicate panel".into()), scroll.clone()),
    ] {
        assert_refusal(&mut mirror, &mut legacy, target.clone(), &target, action);
    }
    let page_target = Target::Page;
    let block = Target::Block("Exact panel".into());
    let scroll_ids = |mirror: &mut MirrorEngine, legacy: &mut LegacyEngine<'_>, target: &Target| {
        (
            mirror
                .resolve(tab, target, Some(&scroll), deadline())
                .unwrap(),
            legacy
                .resolve(tab, target, Some(&scroll), deadline())
                .unwrap(),
        )
    };
    for (target, legacy_target, action, (addressed, legacy_addressed), code) in [
        (
            page_target.clone(),
            page_target.clone(),
            click.clone(),
            scroll_ids(&mut mirror, &mut legacy, &page_target),
            RefusalCode::TargetKind,
        ),
        (
            block.clone(),
            block.clone(),
            click.clone(),
            scroll_ids(&mut mirror, &mut legacy, &block),
            RefusalCode::TargetKind,
        ),
        (
            Target::Css("#operate".into()),
            Target::Css("#operate".into()),
            click.clone(),
            (operate, legacy_operate),
            RefusalCode::TargetKind,
        ),
        (
            named("Disabled"),
            named("Disabled"),
            click.clone(),
            ids("Disabled"),
            RefusalCode::ElementDisabled,
        ),
        (
            Target::Id(operate),
            Target::Id(legacy_operate),
            Action::Select {
                option: "One".into(),
            },
            (operate, legacy_operate),
            RefusalCode::TargetKind,
        ),
        (
            named("Readonly"),
            named("Readonly"),
            Action::Fill { text: "Ada".into() },
            ids("Readonly"),
            RefusalCode::ElementReadonly,
        ),
        (
            named("Choice"),
            named("Choice"),
            Action::Select {
                option: "Absent".into(),
            },
            ids("Choice"),
            RefusalCode::CdpOptionUnavailable,
        ),
        (
            named("Choice"),
            named("Choice"),
            Action::Select {
                option: "Ambiguous".into(),
            },
            ids("Choice"),
            RefusalCode::CdpOptionAmbiguous,
        ),
        (
            Target::Css("#operate".into()),
            Target::Css("#operate".into()),
            upload,
            (operate, legacy_operate),
            RefusalCode::UploadCssNotFileInput,
        ),
    ] {
        assert_eq!(
            mirror.resolve(tab, &target, Some(&action), deadline()),
            Ok(addressed),
            "{target:?} {action:?}"
        );
        assert_eq!(
            legacy.resolve(tab, &legacy_target, Some(&action), deadline()),
            Ok(legacy_addressed)
        );
        let refusal = mirror
            .act(
                tab,
                target.clone(),
                action.clone(),
                ActOptions::default(),
                deadline(),
            )
            .unwrap_err();
        assert_eq!(refusal.code, code, "{target:?} {action:?}: {refusal:?}");
    }
    eval(
        &mut command,
        &page.session_id,
        "document.querySelector('#operate').remove()",
    );
    assert_refusal(
        &mut mirror,
        &mut legacy,
        named("Operate"),
        &named("Operate"),
        click.clone(),
    );
    let removed = Target::Id(operate);
    let refusal = mirror
        .resolve(tab, &removed, Some(&click), deadline())
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::CdpNodeGone);
    assert_eq!(
        mirror
            .act(tab, removed, click, ActOptions::default(), deadline())
            .unwrap_err(),
        refusal
    );
    assert_eq!(
        eval(&mut command, &page.session_id, "inputEvents.length"),
        0
    );
    issuer.shutdown(deadline());
    mirror.shutdown(deadline());
}

fn blocks_with_label(block: &Block, label: &str) -> Vec<NodeId> {
    block
        .label
        .as_deref()
        .filter(|actual| *actual == label)
        .map(|_| block.id)
        .into_iter()
        .chain(
            block
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Block(block) => Some(block),
                    _ => None,
                })
                .flat_map(|block| blocks_with_label(block, label)),
        )
        .collect()
}

#[test]
fn resolve_reads_exact_block_labels_and_scroll_filters_by_scrollability() {
    if !live() {
        return;
    }
    let port = serve(&[(
        "/",
        r#"
        <section aria-label="Plain box"><p>Plain</p></section>
        <section aria-label="Mixed box"><p>Plain duplicate</p></section>
        <section aria-label="Mixed box" style="height:70px;overflow:auto">
            <p style="height:400px">Scrollable duplicate</p>
        </section>
    "#,
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut mirror = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let mut legacy_connection = connect_to(&chrome);
    let mut legacy = LegacyEngine::new(&mut legacy_connection, EngineConfig::default(), None);
    let mirror_model = mirror.look(tab, None, None, deadline()).unwrap().model;
    let legacy_model = legacy.look(tab, None, None, deadline()).unwrap().model;
    let scroll = Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 });
    for (label, count) in [("Plain box", 1), ("Mixed box", 2), ("plain box", 0)] {
        let target = Target::Block(label.into());
        let ids = blocks_with_label(&mirror_model.body, label);
        let legacy_ids = blocks_with_label(&legacy_model.body, label);
        assert_eq!(ids.len(), count);
        assert_eq!(legacy_ids.len(), count);
        let read = mirror.resolve(tab, &target, None, deadline());
        let legacy_read = legacy.resolve(tab, &target, None, deadline());
        match ids.as_slice() {
            [only] => {
                assert_eq!(read, Ok(*only));
                assert_eq!(legacy_read, Ok(legacy_ids[0]));
            }
            _ => {
                let mut error = read.unwrap_err();
                assert_eq!(
                    error.code,
                    if count == 0 {
                        RefusalCode::LocateNotFound
                    } else {
                        RefusalCode::LocateAmbiguous
                    }
                );
                assert_eq!(error.candidates, ids);
                assert_eq!(error.details["count"], count);
                let mut expected = legacy_read.unwrap_err();
                assert_eq!(expected.candidates, legacy_ids);
                expected.legacy = None;
                error.candidates.clone_from(&legacy_ids);
                for (entry, id) in error.details["candidates"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .zip(&error.candidates)
                {
                    entry["id"] = serde_json::json!(id);
                }
                assert_eq!(error, expected);
            }
        }
        let mirror_scroll = mirror.resolve(tab, &target, Some(&scroll), deadline());
        let legacy_scroll = legacy.resolve(tab, &target, Some(&scroll), deadline());
        if label == "Mixed box" {
            assert_eq!(mirror_scroll, Ok(ids[1]));
            assert_eq!(legacy_scroll, Ok(legacy_ids[1]));
        } else {
            let mut expected = legacy_scroll.unwrap_err();
            expected.legacy = None;
            assert_eq!(expected.code, RefusalCode::LocateNotFound);
            assert_eq!(mirror_scroll, Err(expected));
        }
    }
    mirror.shutdown(deadline());
}
