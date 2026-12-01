use std::collections::HashSet;

use serde_json::Value;

use crate::secret_value::is_secret_input_type;

/// The backend node ids of the inputs whose value tabref must not print,
/// by their node name and `type` attribute in a `DOMSnapshot.captureSnapshot`.
/// Names and attributes are indexes into the capture's shared `strings`
/// table.
pub(crate) fn collect_secret_fields(capture: &Value) -> HashSet<i64> {
    let empty = Vec::new();
    let strings = capture
        .get("strings")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let string = |index: &Value| {
        index
            .as_u64()
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| strings.get(index))
            .and_then(Value::as_str)
    };
    let documents = capture
        .get("documents")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let mut secret = HashSet::new();
    for nodes in documents
        .iter()
        .filter_map(|document| document.get("nodes"))
    {
        let backends = nodes.get("backendNodeId").and_then(Value::as_array);
        let names = nodes.get("nodeName").and_then(Value::as_array);
        let attributes = nodes.get("attributes").and_then(Value::as_array);
        let (Some(backends), Some(names), Some(attributes)) = (backends, names, attributes) else {
            continue;
        };
        for ((backend, name), pairs) in backends.iter().zip(names).zip(attributes) {
            if !string(name).is_some_and(|name| name.eq_ignore_ascii_case("input")) {
                continue;
            }
            let input_type = pairs.as_array().and_then(|pairs| {
                pairs
                    .chunks(2)
                    .find(|pair| {
                        pair.first()
                            .and_then(string)
                            .is_some_and(|key| key.eq_ignore_ascii_case("type"))
                    })
                    .and_then(|pair| pair.get(1))
                    .and_then(string)
            });
            if input_type.is_some_and(is_secret_input_type) {
                secret.extend(backend.as_i64());
            }
        }
    }
    secret
}

#[cfg(test)]
#[path = "secret_fields_tests.rs"]
mod tests;
