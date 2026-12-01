use std::collections::HashSet;

use serde_json::json;

use super::collect_secret_fields;

#[test]
fn password_inputs_of_every_document_are_secret() {
    let capture = json!({
        "strings": ["INPUT", "type", "password", "text", "DIV", "PASSWORD", "TYPE"],
        "documents": [
            { "nodes": {
                "backendNodeId": [1, 2, 3, 4],
                "nodeName": [4, 0, 0, 0],
                "attributes": [[1, 2], [1, 2], [1, 3], []],
            } },
            { "nodes": {
                "backendNodeId": [10, 11],
                "nodeName": [0, 4],
                "attributes": [[6, 5], [1, 2]],
            } },
        ],
    });

    assert_eq!(collect_secret_fields(&capture), HashSet::from([2, 10]));
}

#[test]
fn a_password_autocomplete_counts_on_an_input_only() {
    let capture = json!({
        "strings": ["INPUT", "type", "text", "autocomplete", "username current-password", "email", "TEXTAREA", "new-password"],
        "documents": [{ "nodes": {
            "backendNodeId": [1, 2, 3, 4],
            "nodeName": [0, 0, 0, 6],
            "attributes": [[1, 2, 3, 4], [3, 5], [1, 2], [3, 7]],
        } }],
    });

    assert_eq!(collect_secret_fields(&capture), HashSet::from([1]));
}

#[test]
fn a_masked_text_style_is_secret_on_any_element() {
    let capture = json!({
        "strings": ["INPUT", "DIV", "block", "visible", "static", "disc", "none", "TEXTAREA"],
        "documents": [{
            "nodes": {
                "backendNodeId": [1, 2, 3, 4],
                "nodeName": [0, 1, 0, 7],
                "attributes": [[], [], [], []],
            },
            "layout": {
                "nodeIndex": [0, 1, 2, 3],
                "styles": [[2, 3, 4, 5], [2, 3, 4, 5], [2, 3, 4, 6], [2, 3, 4]],
            },
        }],
    });

    assert_eq!(collect_secret_fields(&capture), HashSet::from([1, 2]));
}

#[test]
fn a_capture_without_names_has_no_secret_fields() {
    let capture = json!({
        "strings": ["type", "password"],
        "documents": [{ "nodes": { "backendNodeId": [1], "attributes": [[0, 1]] } }],
    });

    assert!(collect_secret_fields(&capture).is_empty());
}
