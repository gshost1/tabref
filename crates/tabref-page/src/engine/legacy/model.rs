use tabref_core::contract::{Block, BlockKind, Control, Item, NodeId, StableKey};

use super::id::{child_id, element_id};
use crate::{ElementToken, PageOutline};

pub(super) fn model_block(source: crate::Block, id: NodeId) -> Block {
    let items = source
        .items
        .into_iter()
        .enumerate()
        .map(|(index, item)| match item {
            crate::Item::Text(text) => Item::Text {
                id: child_id(id, "text", index),
                text,
            },
            crate::Item::Break => Item::Break {
                id: child_id(id, "break", index),
            },
            crate::Item::Block(block) => {
                Item::Block(model_block(block, child_id(id, "block", index)))
            }
            crate::Item::Control(control) => {
                Item::Control(model_control(control, child_id(id, "control", index)))
            }
        })
        .collect();
    Block {
        id,
        kind: source.kind,
        items,
        key: source.key,
        label: source.label,
        stable: None,
    }
}

pub(super) fn model_control(source: crate::Control, fallback: NodeId) -> Control {
    let token = source
        .ref_text
        .as_deref()
        .and_then(|text| ElementToken::parse(text).ok());
    let id = token
        .as_ref()
        .map_or(fallback, |token| element_id(token, "control"));
    Control {
        id,
        stable: StableKey {
            key: format!("sk1:{}:{}", source.role, source.name),
            ambiguous: true,
        },
        role: source.role,
        name: source.name,
        href: source.href,
        value: source.value,
        states: source.states,
        options: source.options,
        clickable: false,
        addressable: token.is_some(),
    }
}

pub(super) fn dialogs(blocks: Vec<crate::Block>, id: NodeId) -> Block {
    let mut source = crate::Block::new(BlockKind::Dialogs);
    source.items = blocks.into_iter().map(crate::Item::Block).collect();
    model_block(source, id)
}

pub fn outline_of(
    model: &tabref_core::contract::PageModel,
    label: impl Fn(NodeId) -> Option<String>,
) -> PageOutline {
    PageOutline {
        body: outline_block(&model.body, &label),
        dialogs: model
            .dialogs
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Block(block) => Some(outline_block(block, &label)),
                _ => None,
            })
            .collect(),
        frames: model.frames.stats,
    }
}

fn outline_block(block: &Block, label: &impl Fn(NodeId) -> Option<String>) -> crate::Block {
    crate::Block {
        kind: block.kind.clone(),
        key: block.key.clone(),
        label: block.label.clone(),
        items: block
            .items
            .iter()
            .map(|item| match item {
                Item::Text { text, .. } => crate::Item::Text(text.clone()),
                Item::Break { .. } => crate::Item::Break,
                Item::Block(block) => crate::Item::Block(outline_block(block, label)),
                Item::Control(control) => crate::Item::Control(crate::Control {
                    ref_text: if control.addressable {
                        label(control.id)
                    } else {
                        None
                    },
                    role: control.role.clone(),
                    name: control.name.clone(),
                    href: control.href.clone(),
                    value: control.value.clone(),
                    states: control.states.clone(),
                    options: control.options.clone(),
                }),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use tabref_core::contract::{Frames, NodeId, PageModel};

    use super::{dialogs, element_id, model_block, outline_of};
    use crate::outline::test_dom::TestDom;
    use crate::{ElementToken, OutlineInput, RefLabel, build_outline};

    #[test]
    fn round_trips_outline_with_text_breaks_dialogs_and_labeled_controls() {
        let mut dom = TestDom::new();
        let paragraph = dom.element(2, "p", &[], Some("block"));
        dom.text(paragraph, "some text", true);
        dom.element(paragraph, "br", &[], Some("inline"));
        dom.text(paragraph, "more text", true);
        let dialog = dom.element(2, "dialog", &[("aria-label", "Settings")], Some("block"));
        let button = dom.element(dialog, "button", &[], Some("inline-block"));
        dom.text(button, "Save", true);
        let token = ElementToken {
            target_id: dom.tree.target_id.clone(),
            frame_id: dom.tree.frame_id.clone(),
            loader_id: "L1".into(),
            backend_node_id: dom.tree.nodes[button].backend_id,
        };
        let key = (token.target_id.clone(), token.backend_node_id);
        let mut input = OutlineInput {
            trees: vec![dom.tree],
            ..OutlineInput::default()
        };
        input.refs.insert(
            key.clone(),
            RefLabel {
                ref_text: "e7".into(),
                role: "button".into(),
                name: Some("Save".into()),
                ..RefLabel::default()
            },
        );
        let expected = build_outline(&input);
        assert_eq!(expected.dialogs.len(), 1);
        input.refs.get_mut(&key).unwrap().ref_text = token.to_string();
        let outline = build_outline(&input);
        let model = PageModel {
            tab: token.target_id.clone(),
            version: 1,
            url: String::new(),
            title: String::new(),
            body: model_block(outline.body, NodeId(1)),
            dialogs: dialogs(outline.dialogs, NodeId(2)),
            ref_order: Vec::new(),
            frames: Frames {
                stats: outline.frames,
                skipped: Vec::new(),
            },
            truncated: None,
        };
        let id = element_id(&token, "control");
        assert_eq!(
            outline_of(&model, |node| (node == id).then(|| "e7".into())),
            expected
        );
    }
}
