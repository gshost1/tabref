#![allow(clippy::unwrap_used)]

use super::*;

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
