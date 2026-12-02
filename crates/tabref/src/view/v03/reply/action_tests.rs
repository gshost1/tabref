#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn select_receipt_omits_options_and_keeps_state() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/golden/0.3/reply/a71-select.json"
    ))
    .unwrap();
    let action = serde_json::from_value(fixture["action"].clone()).unwrap();
    let look: Look = serde_json::from_value(fixture["look"].clone()).unwrap();
    let outcome: ActionOutcome = serde_json::from_value(fixture["outcome"].clone()).unwrap();
    let Some(super::super::super::body::Node::Control(control)) =
        super::super::super::body::find(&look.model.body, outcome.target)
    else {
        panic!("the select fixture requires a target control");
    };
    assert!(!control.options.is_empty());
    let input = ActionReply {
        action: &action,
        outcome: &outcome,
        look: &look,
        before: None,
        url_before: &look.model.url,
        cursor: None,
        since_cursor: None,
        notes: &[],
        new_tab: None,
        downloads: &BTreeMap::new(),
    };
    let mut refs = RefBook::memory(&look.model.tab, 7, Default::default());
    assert_eq!(
        receipt::receipt(&input, &mut refs),
        (
            "ok select [e7 select Size = \"M\" (focused)]".into(),
            Some(outcome.target)
        )
    );
}

#[test]
fn navigation_keeps_the_line_and_full_view_even_with_many_changes() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/golden/0.3/reply/b6-navigate.json"
    ))
    .unwrap();
    let action = serde_json::from_value(fixture["action"].clone()).unwrap();
    let look: Look = serde_json::from_value(fixture["look"].clone()).unwrap();
    let mut outcome: ActionOutcome = serde_json::from_value(fixture["outcome"].clone()).unwrap();
    let cursor: Cursor = serde_json::from_value(fixture["session"]["cursor"].clone()).unwrap();
    let Since::Changes(changes) = &mut outcome.changes else {
        panic!("the navigation fixture requires changes");
    };
    changes
        .records
        .extend((0..13).map(|n| tabref_core::contract::Change::Text {
            id: NodeId(n),
            old: "old".into(),
            new: "new".into(),
        }));
    let input = ActionReply {
        action: &action,
        outcome: &outcome,
        look: &look,
        before: None,
        url_before: "https://fixture.test/start",
        cursor: Some(&cursor),
        since_cursor: None,
        notes: &[],
        new_tab: None,
        downloads: &BTreeMap::new(),
    };
    let mut refs = RefBook::memory(&look.model.tab, 1, Default::default());
    let reply = render_action(&input, &mut refs);
    assert!(
        reply
            .text
            .contains("-> /cart \"Cart\"\npage changed: full view\npage "),
        "{}",
        reply.text
    );
    assert!(!reply.text.contains("more changes:"));
}

#[test]
fn navigation_labels_untitled_pages_and_keeps_the_reload_suffix() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/golden/0.3/reply/b6-navigate.json"
    ))
    .unwrap();
    let action = serde_json::from_value(fixture["action"].clone()).unwrap();
    let mut outcome: ActionOutcome = serde_json::from_value(fixture["outcome"].clone()).unwrap();
    let mut look: Look = serde_json::from_value(fixture["look"].clone()).unwrap();
    let url = "https://fixture.test/cart?token=se%20cret%E2%9C%93&x=a%2Fb";
    look.model.url = url.to_owned();
    let Since::Changes(changes) = &mut outcome.changes else {
        panic!("the navigation fixture requires changes");
    };
    changes.records = vec![tabref_core::contract::Change::Title {
        old: "Start".into(),
        new: "fixture.test/cart?token=se cret✓&x=a%2Fb".into(),
    }];
    for (title, url_before, expected) in [
        ("", "https://fixture.test/start", "(untitled)"),
        (url, "https://fixture.test/start", "(untitled)"),
        (
            "https://fixture.test/cart?token=se cret✓&x=a/b",
            "https://fixture.test/start",
            "(untitled)",
        ),
        (
            "fixture.test/cart?token=se cret✓&x=a%2Fb",
            "https://fixture.test/start",
            "(untitled)",
        ),
        (url, url, "(untitled); page reloaded"),
        ("Cart", "https://fixture.test/start", "\"Cart\""),
    ] {
        look.model.title = title.to_owned();
        let input = ActionReply {
            action: &action,
            outcome: &outcome,
            look: &look,
            before: None,
            url_before,
            cursor: None,
            since_cursor: None,
            notes: &[],
            new_tab: None,
            downloads: &BTreeMap::new(),
        };
        let mut refs = RefBook::memory(&look.model.tab, 1, Default::default());
        let reply = render_action(&input, &mut refs);
        let navigation = format!("-> /cart?token=REDACTED&x=a%2Fb {expected}");
        assert!(
            reply.text.lines().any(|line| line == navigation),
            "{}",
            reply.text
        );
        assert!(
            reply.digest.ends_with(&format!("; {navigation}")),
            "{}",
            reply.digest
        );
        let json = serde_json::to_value(super::super::action_json(
            "tabref do click",
            &reply,
            &input,
            &refs,
        ))
        .unwrap();
        assert_eq!(
            json["data"]["outcome"]["changes"]["changes"]["records"][0]["title"]["new"],
            ""
        );
        assert_eq!(
            json["data"]["changes"]["changes"]["records"][0]["title"]["old"],
            "Start"
        );
        assert!(!json.to_string().contains("se cret✓"), "{json}");
    }
}

#[test]
fn missing_after_look_keeps_the_receipt_without_a_view_or_cursor_update() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/golden/0.3/reply/a75-since-gone.json"
    ))
    .unwrap();
    let action = serde_json::from_value(fixture["action"].clone()).unwrap();
    let look: Look = serde_json::from_value(fixture["look"].clone()).unwrap();
    let cursor: Cursor = serde_json::from_value(fixture["session"]["cursor"].clone()).unwrap();
    let outcome = serde_json::from_value(fixture["outcome"].clone()).unwrap();
    let input = ActionReply {
        action: &action,
        outcome: &outcome,
        look: &look,
        before: None,
        url_before: &look.model.url,
        cursor: Some(&cursor),
        since_cursor: None,
        notes: &[],
        new_tab: None,
        downloads: &BTreeMap::new(),
    };
    for (closed, effect) in [
        (false, "page changed: view unavailable"),
        (true, "page changed: tab closed"),
    ] {
        let mut refs = RefBook::memory(&look.model.tab, 1, Default::default());
        let reply = render_action_without_view(&input, &mut refs, closed);
        let lines = reply.text.lines().collect::<Vec<_>>();
        assert!(lines[0].starts_with("ok "), "{}", reply.text);
        assert_eq!(&lines[1..], &[effect]);
        assert_eq!(reply.digest, format!("{}; {effect}", lines[0]));
        assert!(reply.cursor.is_none());
        let json = serde_json::to_value(super::super::action_json(
            "tabref do click",
            &reply,
            &input,
            &refs,
        ))
        .unwrap();
        assert!(json["data"]["view"].is_null());
        assert!(json["data"]["changes"].is_null());
    }
}
