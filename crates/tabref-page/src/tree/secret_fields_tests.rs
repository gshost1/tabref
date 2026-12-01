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

    assert_eq!(
        collect_secret_fields(&capture, "fields-tab-1"),
        HashSet::from([2, 10])
    );
}

#[test]
fn only_a_current_password_autocomplete_is_secret() {
    let capture = json!({
        "strings": ["INPUT", "type", "text", "autocomplete", "username current-password", "email", "TEXTAREA", "new-password"],
        "documents": [{ "nodes": {
            "backendNodeId": [1, 2, 3, 4],
            "nodeName": [0, 0, 0, 6],
            "attributes": [[1, 2, 3, 4], [3, 5], [1, 2], [3, 7]],
        } }],
    });

    assert_eq!(
        collect_secret_fields(&capture, "autocomplete-tab"),
        HashSet::from([1])
    );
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

    assert_eq!(
        collect_secret_fields(&capture, "fields-tab-2"),
        HashSet::from([1, 2])
    );
}

#[test]
fn a_capture_without_names_has_no_secret_fields() {
    let capture = json!({
        "strings": ["type", "password"],
        "documents": [{ "nodes": { "backendNodeId": [1], "attributes": [[0, 1]] } }],
    });

    assert!(collect_secret_fields(&capture, "fields-tab-3").is_empty());
}

#[test]
fn an_input_seen_as_a_password_stays_secret_as_a_text_field_of_its_document() {
    let capture = |kind: &str, loader: &str| {
        json!({
            "strings": ["INPUT", "type", kind],
            "documents": [{
                "loaderId": loader,
                "nodes": {
                    "backendNodeId": [31],
                    "nodeName": [0],
                    "attributes": [[1, 2]],
                },
            }],
        })
    };
    assert!(collect_secret_fields(&capture("text", "L1"), "toggle-tab").is_empty());
    assert_eq!(
        collect_secret_fields(&capture("password", "L1"), "toggle-tab"),
        HashSet::from([31])
    );
    assert_eq!(
        collect_secret_fields(&capture("text", "L1"), "toggle-tab"),
        HashSet::from([31])
    );
    assert!(collect_secret_fields(&capture("text", "L2"), "toggle-tab").is_empty());
}

#[test]
fn every_node_inside_a_secret_field_is_secret() {
    let capture = json!({
        "strings": ["INPUT", "type", "password", "DIV", "#text", "SPAN"],
        "documents": [{ "nodes": {
            "backendNodeId": [1, 2, 3, 4, 5],
            "nodeName": [3, 0, 3, 4, 5],
            "parentIndex": [-1, 0, 1, 2, 0],
            "attributes": [[], [1, 2], [], [], []],
        } }],
    });

    assert_eq!(
        collect_secret_fields(&capture, "inside-tab"),
        HashSet::from([2, 3, 4])
    );
}
