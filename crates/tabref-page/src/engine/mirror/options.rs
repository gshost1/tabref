use tabref_core::contract::SelectOption;

use crate::mirror::Node;

use super::replay::FrameDom;

pub(super) fn options(select: &Node, dom: &FrameDom) -> Vec<SelectOption> {
    let mut pending: Vec<_> = select.kids.iter().rev().copied().collect();
    let mut result = Vec::new();
    while let Some(id) = pending.pop() {
        let Some(node) = dom.nodes.get(&id) else {
            continue;
        };
        if node.tag.as_deref() != Some("option") {
            pending.extend(node.kids.iter().rev().copied());
            continue;
        }
        let text: String = node
            .kids
            .iter()
            .filter_map(|id| dom.nodes.get(id)?.text.as_deref())
            .collect();
        let label = node
            .attrs
            .get("label")
            .cloned()
            .unwrap_or_else(|| text.trim().to_owned());
        let value = node
            .attrs
            .get("value")
            .cloned()
            .unwrap_or_else(|| text.trim().to_owned());
        let index = result.len();
        let selected = select.properties.selected_indexes.as_ref().map_or_else(
            || {
                select
                    .properties
                    .selected_index
                    .and_then(|i| usize::try_from(i).ok())
                    == Some(index)
            },
            |indices| indices.iter().any(|&i| i as usize == index),
        );
        result.push(SelectOption {
            label,
            value,
            selected,
        });
    }
    result
}
