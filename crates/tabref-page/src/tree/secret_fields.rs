use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::secret_value::SecretFacts;

const TEXT_SECURITY_SLOT: usize = 3;

/// The backend node ids of the elements whose value tabref must not print,
/// by the [`SecretFacts`] a `DOMSnapshot.captureSnapshot` of tab
/// `target_id` holds: node name, `type` attribute and the computed
/// `-webkit-text-security` its layout reports, or an input seen as a
/// password input earlier in the tab. Names, attributes and
/// styles are indexes into the capture's shared `strings` table.
pub(crate) fn collect_secret_fields(capture: &Value, target_id: &str) -> HashSet<i64> {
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
    for document in documents {
        let Some(nodes) = document.get("nodes") else {
            continue;
        };
        let column = |name: &str| nodes.get(name).and_then(Value::as_array).unwrap_or(&empty);
        let (backends, names, attributes) = (
            column("backendNodeId"),
            column("nodeName"),
            column("attributes"),
        );
        let security = text_security(document, &string);
        for (index, backend) in backends.iter().enumerate() {
            let attribute = |wanted: &str| {
                attributes
                    .get(index)
                    .and_then(Value::as_array)?
                    .chunks(2)
                    .find(|pair| {
                        pair.first()
                            .and_then(string)
                            .is_some_and(|key| key.eq_ignore_ascii_case(wanted))
                    })
                    .and_then(|pair| pair.get(1))
                    .and_then(string)
            };
            let input = names
                .get(index)
                .and_then(string)
                .is_some_and(|name| name.eq_ignore_ascii_case("input"));
            let facts = SecretFacts {
                input_type: input.then(|| attribute("type").unwrap_or("text")),
                text_security: security.get(&index).copied(),
            };
            if let Some(backend) = backend.as_i64()
                && facts.is_secret_in(target_id, backend)
            {
                secret.insert(backend);
            }
        }
    }
    secret
}

fn text_security<'a>(
    document: &Value,
    string: &impl Fn(&Value) -> Option<&'a str>,
) -> HashMap<usize, &'a str> {
    let column = |name: &str| {
        document
            .pointer(&format!("/layout/{name}"))
            .and_then(Value::as_array)
    };
    let (Some(indexes), Some(styles)) = (column("nodeIndex"), column("styles")) else {
        return HashMap::new();
    };
    indexes
        .iter()
        .zip(styles)
        .filter_map(|(index, style)| {
            let index = usize::try_from(index.as_u64()?).ok()?;
            let security = string(style.as_array()?.get(TEXT_SECURITY_SLOT)?)?;
            Some((index, security))
        })
        .collect()
}

#[cfg(test)]
#[path = "secret_fields_tests.rs"]
mod tests;
