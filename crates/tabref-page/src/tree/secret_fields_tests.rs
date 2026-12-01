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
fn a_capture_without_names_has_no_secret_fields() {
    let capture = json!({
        "strings": ["type", "password"],
        "documents": [{ "nodes": { "backendNodeId": [1], "attributes": [[0, 1]] } }],
    });

    assert!(collect_secret_fields(&capture).is_empty());
}
