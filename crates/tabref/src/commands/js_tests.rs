use serde_json::json;

use super::outcome;

#[test]
fn prints_strings_verbatim_and_other_values_as_compact_json() {
    let text = outcome(json!("line\n\"quoted\""));
    assert_eq!(text.text.as_bytes(), b"line\n\"quoted\"");
    assert_eq!(text.data, json!({ "value": "line\n\"quoted\"" }));
    assert_eq!(
        outcome(json!(["visible", true])).text.as_bytes(),
        b"[\"visible\",true]"
    );
}
