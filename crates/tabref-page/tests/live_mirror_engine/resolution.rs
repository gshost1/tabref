use tabref_core::contract::{
    ActOptions, Action, Engine, EngineConfig, Locator, NodeId, RefusalCode, ScrollTo, Target,
};
use tabref_page::engine::MirrorEngine;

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
    let locate = |name: &str| Locator {
        name: Some(name.into()),
        ..Locator::default()
    };
    let named = |name| Target::Locate(locate(name));
    let model = mirror.look(tab, None, None, deadline()).unwrap().model;
    let operate = model
        .ref_order
        .iter()
        .find(|node| node.name.as_deref() == Some("Operate"))
        .unwrap()
        .id;
    let click = Action::Click { count: 1 };
    assert_eq!(
        mirror
            .resolve(tab, &named("Operate"), None, deadline())
            .unwrap(),
        operate
    );
    assert_eq!(
        mirror
            .resolve(tab, &named("Operate"), Some(&click), deadline())
            .unwrap(),
        operate
    );
    assert!(
        mirror
            .resolve(tab, &named("Disabled"), None, deadline())
            .is_ok()
    );

    let mut issuer = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let foreign = issuer
        .look(tab, None, None, deadline())
        .unwrap()
        .model
        .ref_order[0]
        .id;
    let assert_refusal = |mirror: &mut MirrorEngine, target: Target, action: Action| {
        let actual = mirror.resolve(tab, &target, Some(&action), deadline());
        let expected = mirror.act(
            tab,
            target.clone(),
            action.clone(),
            ActOptions::default(),
            deadline(),
        );
        assert_eq!(
            actual.unwrap_err(),
            expected.unwrap_err(),
            "{target:?} {action:?}"
        );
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
        (Target::Page, click.clone()),
        (Target::Css("#operate".into()), click.clone()),
        (Target::Block("Exact panel".into()), click.clone()),
        (Target::Css("[".into()), upload.clone()),
        (Target::Css("#no-match".into()), upload.clone()),
        (Target::Css("input[type=file]".into()), upload.clone()),
        (Target::Block("Missing".into()), scroll.clone()),
        (Target::Block("Duplicate panel".into()), scroll),
    ] {
        assert_refusal(&mut mirror, target, action);
    }
    let id = |name| {
        model
            .ref_order
            .iter()
            .find(|node| node.name.as_deref() == Some(name))
            .unwrap()
            .id
    };
    for (target, action, addressed, code) in [
        (
            named("Disabled"),
            click.clone(),
            id("Disabled"),
            RefusalCode::ElementDisabled,
        ),
        (
            Target::Id(operate),
            Action::Select {
                option: "One".into(),
            },
            operate,
            RefusalCode::TargetKind,
        ),
        (
            named("Readonly"),
            Action::Fill { text: "Ada".into() },
            id("Readonly"),
            RefusalCode::ElementReadonly,
        ),
        (
            named("Choice"),
            Action::Select {
                option: "Absent".into(),
            },
            id("Choice"),
            RefusalCode::CdpOptionUnavailable,
        ),
        (
            named("Choice"),
            Action::Select {
                option: "Ambiguous".into(),
            },
            id("Choice"),
            RefusalCode::CdpOptionAmbiguous,
        ),
        (
            named("Operate"),
            Action::Click { count: 0 },
            operate,
            RefusalCode::InvalidArgs,
        ),
        (
            Target::Css("#operate".into()),
            upload,
            operate,
            RefusalCode::UploadCssNotFileInput,
        ),
    ] {
        assert_eq!(
            mirror.resolve(tab, &target, Some(&action), deadline()),
            Ok(addressed)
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
    assert_refusal(&mut mirror, Target::Id(operate), click);
    assert_eq!(
        eval(&mut command, &page.session_id, "inputEvents.length"),
        0
    );
    issuer.shutdown(deadline());
    mirror.shutdown(deadline());
}
