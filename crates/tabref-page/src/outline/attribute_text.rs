use super::dom_node::DomNode;
use super::dom_tree::DomTree;
use super::element_kind::matching_field;
use super::text_runs::squash;
use crate::secret_memory::DocKey;
use crate::secret_value::is_secret_field;

const SEARCHED_ATTRIBUTES: &[&str] = &["aria-label", "title", "alt", "placeholder", "value"];

/// The attribute texts a search reads on an element, squashed: its label,
/// title, alt text, placeholder and `value`. The `value` of a password
/// input is left out, so a search can neither print nor confirm it.
pub(crate) fn attribute_text<'a>(
    doc: DocKey<'_>,
    node: &'a DomNode,
) -> impl Iterator<Item = String> + 'a {
    let secret = is_secret_field(doc, node);
    SEARCHED_ATTRIBUTES
        .iter()
        .filter(move |name| !(secret && **name == "value"))
        .filter_map(|name| node.attr(name))
        .map(squash)
}

/// The first searched attribute text of `node` that holds `needle`, every
/// other one that does going to `alternative`.
pub(crate) fn matching_attribute(
    tree: &DomTree,
    node: &DomNode,
    needle: &[char],
    alternative: impl FnMut(&str),
) -> String {
    matching_field(attribute_text(tree.doc(), node), needle, alternative)
}

#[cfg(test)]
#[path = "attribute_text_tests.rs"]
mod tests;
