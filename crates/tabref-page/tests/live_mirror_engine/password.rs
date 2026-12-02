use std::{fs, process::Command};

use serde::Serialize;
use serde_json::json;
use tabref_cdp::{BindingEvent, CdpConnection};
use tabref_core::contract::{
    ActOptions, Action, Block, Deadline, ElementState, Engine, EngineConfig, Item, Readback,
    Target, WaitFor, WaitOutcome,
};
use tabref_page::{engine::MirrorEngine, mirror::Mirror};

use crate::common::{connect_to, deadline, eval, launch, live, open_tab, serve};

fn protected(data: &impl Serialize) {
    assert!(!serde_json::to_string(data).unwrap().contains("hunter2"));
}

fn payloads(tap: &mut CdpConnection, observer: &Mirror) -> Vec<String> {
    tap.take_binding_events(observer.binding_name())
        .into_iter()
        .filter_map(|event| match event {
            BindingEvent::Call(call) => Some(call.payload),
            BindingEvent::Lifecycle(_) => None,
        })
        .collect()
}

fn values(block: &Block) -> Vec<String> {
    block
        .items
        .iter()
        .flat_map(|item| match item {
            Item::Control(control) => control.value.iter().cloned().collect(),
            Item::Block(child) => values(child),
            _ => vec![],
        })
        .collect()
}

#[test]
fn passwords_are_masked_before_leaving_the_page() {
    if !live() {
        return;
    }
    if std::env::var_os("TABREF_TEST_PASSWORD_CHILD").is_none() {
        let chrome = launch();
        let record = chrome.browser.profile_dir.join("record");
        let verify = chrome.browser.profile_dir.join("verify.jsonl");
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "password::passwords_are_masked_before_leaving_the_page",
                "--nocapture",
            ])
            .env("TABREF_ENGINE_RECORD", &record)
            .env("TABREF_MIRROR_VERIFY", &verify)
            .env("TABREF_TEST_PASSWORD_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let record = std::env::var_os("TABREF_ENGINE_RECORD").unwrap();
    let verify = std::env::var_os("TABREF_MIRROR_VERIFY").unwrap();
    let port = serve(&[(
        "/",
        concat!(
            "<input id='typed' aria-label='Typed' type='password'>",
            "<input id='scripted' aria-label='Scripted' type='password'>",
            "<input id='defaulted' aria-label='Defaulted' type='password' value='hunter2'>",
        ),
    )]);
    let chrome = launch();
    let mut command = connect_to(&chrome);
    let page = open_tab(&mut command, &format!("http://127.0.0.1:{port}/"));
    let tab = &page.target_id;
    let mut tap = connect_to(&chrome);
    let tap_page = tabref_cdp::attach_to_target(&mut tap, tab, deadline()).unwrap();
    let mut observer = Mirror::install(&mut tap, &tap_page, deadline()).unwrap();
    let dump = observer.dump(&mut tap, tab, None, deadline()).unwrap();
    protected(&dump);
    let mask = "••••••••";
    assert!(
        dump.nodes
            .iter()
            .any(|node| node.attrs.get("value").is_some_and(|value| value == mask))
    );
    let mut engine = MirrorEngine::new(connect_to(&chrome), EngineConfig::default());
    let first = engine.look(tab, None, None, deadline()).unwrap().model;
    protected(&first);
    assert_eq!(values(&first.body), [mask]);

    eval(&mut command, &page.session_id, "typed.focus()");
    command
        .call(
            "Input.insertText",
            json!({"text": "hunter2"}),
            Some(&page.session_id),
            deadline(),
        )
        .unwrap();
    eval(
        &mut command,
        &page.session_id,
        "scripted.value = 'hunter2'; defaulted.setAttribute('value', 'hunter2')",
    );
    observer.flush(&mut tap, tab, deadline()).unwrap();
    let binding = payloads(&mut tap, &observer);
    assert!(binding.iter().any(|payload| payload.contains(mask)));
    assert!(binding.iter().all(|payload| !payload.contains("hunter2")));

    let after = engine
        .look(tab, None, Some(first.version), deadline())
        .unwrap();
    protected(&after.model);
    assert_eq!(values(&after.model.body), [mask, mask, mask]);
    let id = after
        .model
        .ref_order
        .iter()
        .find(|entry| entry.name.as_deref() == Some("Typed"))
        .unwrap()
        .id;
    assert_eq!(
        engine
            .read_element(tab, id, deadline())
            .unwrap()
            .value
            .as_deref(),
        Some(mask)
    );
    let changes = after.since.as_ref().unwrap();
    protected(changes);
    assert!(serde_json::to_string(changes).unwrap().contains(mask));
    let lines = fs::read_to_string(&verify).unwrap();
    assert_eq!(lines.lines().count(), 2);
    assert!(!lines.contains("hunter2"));
    let outcome = engine
        .act(
            tab,
            Target::Id(id),
            Action::Fill {
                text: "hunter2".into(),
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    protected(&outcome);
    assert!(
        matches!(outcome.readback, Some(Readback::Field { value: Some(value) }) if value == mask)
    );
    assert!(!fs::read_to_string(&verify).unwrap().contains("hunter2"));
    let mut saw_model = false;
    let mut saw_changes = false;
    for entry in fs::read_dir(&record).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let data = fs::read_to_string(&path).unwrap();
        assert!(!data.contains("hunter2"));
        saw_model |= name.starts_with("model-") && data.contains(mask);
        saw_changes |= name.starts_with("changes-") && data.contains(mask);
    }
    assert!(saw_model && saw_changes);

    let before_waits = fs::read_to_string(&verify).unwrap().lines().count();
    let wait = || WaitFor::Element {
        target: Target::Id(id),
        state: ElementState::Value("hunter2".into()),
    };
    let matched = engine.wait(tab, wait(), deadline()).unwrap();
    assert!(
        matches!(&matched, WaitOutcome::Element(state) if state.held && state.now.contains(mask))
    );
    protected(&matched);
    eval(
        &mut command,
        &page.session_id,
        "typed.value = 'another-secret'",
    );
    let error = engine
        .wait(tab, wait(), Deadline::after(200).unwrap())
        .unwrap_err();
    assert_eq!(error.code, tabref_core::ErrorCode::Timeout);
    let outputs = [
        serde_json::to_string(&error).unwrap(),
        serde_json::to_string(&engine.events_since(tab, 0).unwrap()).unwrap(),
        fs::read_to_string(&verify).unwrap(),
    ];
    assert_eq!(outputs[2].lines().count(), before_waits + 2);
    for output in outputs.into_iter().chain(
        fs::read_dir(&record)
            .unwrap()
            .map(|entry| fs::read_to_string(entry.unwrap().path()).unwrap()),
    ) {
        assert!(!output.contains("hunter2"));
        assert!(!output.contains("another-secret"));
    }

    eval(&mut command, &page.session_id, "scripted.type = 'text'");
    observer.flush(&mut tap, tab, deadline()).unwrap();
    assert!(
        payloads(&mut tap, &observer)
            .iter()
            .all(|payload| !payload.contains("hunter2"))
    );
    let shown = engine.look(tab, None, None, deadline()).unwrap().model;
    protected(&shown);
    assert_eq!(values(&shown.body), [mask, mask, mask]);

    eval(
        &mut command,
        &page.session_id,
        "scripted.dispatchEvent(new Event('input', {bubbles:true})); scripted.type = 'password'",
    );
    observer.flush(&mut tap, tab, deadline()).unwrap();
    let binding = payloads(&mut tap, &observer);
    assert!(binding.iter().any(|payload| payload.contains(mask)));
    assert!(binding.iter().all(|payload| !payload.contains("hunter2")));
    let hidden = engine
        .look(tab, None, Some(shown.version), deadline())
        .unwrap();
    protected(&hidden.model);
    protected(&hidden.since);
    let Some(tabref_core::contract::Since::Changes(set)) = hidden.since else {
        panic!("expected changes since the already-masked model");
    };
    assert_eq!(
        tabref_core::contract::apply(&shown, &set).unwrap(),
        hidden.model
    );
    assert_eq!(values(&hidden.model.body), [mask, mask, mask]);
    engine.shutdown(deadline());
}
