use super::dom_node::DomNode;
use super::text_runs::squash;
use crate::secret_value::is_secret_field;

const SEARCHED_ATTRIBUTES: &[&str] = &["aria-label", "title", "alt", "placeholder", "value"];

/// The attribute texts a search reads on an element, squashed: its label,
/// title, alt text, placeholder and `value`. The `value` of a password
/// input is left out, so a search can neither print nor confirm it.
pub(crate) fn attribute_text<'a>(
    target_id: &str,
    node: &'a DomNode,
) -> impl Iterator<Item = String> + 'a {
    let secret = is_secret_field(target_id, node);
    SEARCHED_ATTRIBUTES
        .iter()
        .filter(move |name| !(secret && **name == "value"))
        .filter_map(|name| node.attr(name))
        .map(squash)
}

#[cfg(test)]
#[path = "attribute_text_tests.rs"]
mod tests;
