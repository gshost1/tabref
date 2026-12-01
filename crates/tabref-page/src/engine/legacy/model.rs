use std::collections::{BTreeMap, HashMap, HashSet};

use tabref_core::contract::{Block, BlockKind, Control, Item, NodeId, StableKey};
use tabref_core::state;

use super::id::{child_id, element_id};
use crate::outline::outline_builder::{BlockOrigin, ItemOrigin};
use crate::{ElementToken, OutlineInput, PageOutline};

pub(super) struct ModelBuilder<'a> {
    pub(super) input: &'a OutlineInput,
    pub(super) tokens: &'a mut HashMap<NodeId, ElementToken>,
}

impl ModelBuilder<'_> {
    fn id(&mut self, token: Option<ElementToken>, kind: &str, fallback: NodeId) -> NodeId {
        let Some(token) = token else { return fallback };
        let id = element_id(&token, kind);
        self.tokens.insert(id, token);
        id
    }

    pub(super) fn block(
        &mut self,
        source: crate::Block,
        fallback: NodeId,
        mut origin: BlockOrigin,
    ) -> Block {
        let id = self.id(origin.token, "block", fallback);
        let items = source
            .items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let origin = origin.items.remove(&index);
                match item {
                    crate::Item::Text(text) => Item::Text {
                        id: child_id(id, "text", index),
                        text,
                    },
                    crate::Item::Break => Item::Break {
                        id: self.id(node_origin(origin), "break", child_id(id, "break", index)),
                    },
                    crate::Item::Block(block) => {
                        let origin = match origin {
                            Some(ItemOrigin::Block(origin)) => origin,
                            _ => BlockOrigin::default(),
                        };
                        Item::Block(self.block(block, child_id(id, "block", index), origin))
                    }
                    crate::Item::Control(control) => {
                        let origin = node_origin(origin);
                        Item::Control(self.control(control, origin, child_id(id, "control", index)))
                    }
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
            rows_below: None,
        }
    }

    fn control(
        &mut self,
        source: crate::Control,
        origin: Option<ElementToken>,
        fallback: NodeId,
    ) -> Control {
        let token = origin.or_else(|| ref_token(&source));
        let clickable = token.as_ref().is_some_and(|token| {
            self.input
                .refs
                .get(&(token.target_id.clone(), token.backend_node_id))
                .is_some_and(|label| label.clickable)
        });
        let id = self.id(token, "control", fallback);
        control_with_id(source, id, clickable)
    }

    pub(super) fn search_control(
        &mut self,
        source: crate::Control,
        origins: &HashMap<(String, i64), ElementToken>,
        fallback: NodeId,
    ) -> Control {
        let origin = ref_token(&source).and_then(|token| {
            origins
                .get(&(token.target_id, token.backend_node_id))
                .cloned()
        });
        self.control(source, origin, fallback)
    }

    pub(super) fn dialogs(
        &mut self,
        blocks: Vec<crate::Block>,
        id: NodeId,
        origins: BTreeMap<usize, BlockOrigin>,
    ) -> Block {
        let mut source = crate::Block::new(BlockKind::Dialogs);
        source.items = blocks.into_iter().map(crate::Item::Block).collect();
        let items = origins
            .into_iter()
            .map(|(index, origin)| (index, ItemOrigin::Block(origin)))
            .collect();
        self.block(source, id, BlockOrigin { token: None, items })
    }
}

fn node_origin(origin: Option<ItemOrigin>) -> Option<ElementToken> {
    match origin {
        Some(ItemOrigin::Node(token)) => Some(token),
        _ => None,
    }
}

pub(super) fn add_verified_focus(block: &mut Block, focused: &HashSet<NodeId>) {
    for item in &mut block.items {
        match item {
            Item::Block(child) => add_verified_focus(child, focused),
            Item::Control(control) if focused.contains(&control.id) => {
                control.states.push("focused".to_owned());
            }
            _ => {}
        }
    }
}

fn ref_token(source: &crate::Control) -> Option<ElementToken> {
    source
        .ref_text
        .as_deref()
        .and_then(|text| ElementToken::parse(text).ok())
}

fn control_with_id(source: crate::Control, id: NodeId, clickable: bool) -> Control {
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
        clickable,
        addressable: source.ref_text.is_some(),
    }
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
                    states: control
                        .states
                        .iter()
                        .filter(|token| token.as_str() != state::FOCUSED)
                        .cloned()
                        .collect(),
                    options: control.options.clone(),
                }),
            })
            .collect(),
    }
}

#[cfg(test)]
#[track_caller]
pub(crate) fn assert_fixture_round_trip(dom: &crate::outline::test_dom::TestDom) {
    assert_outline_round_trip(&OutlineInput {
        trees: vec![dom.tree.clone()],
        ..OutlineInput::default()
    });
}

#[cfg(test)]
#[track_caller]
pub(crate) fn assert_outline_round_trip(input: &OutlineInput) {
    use tabref_core::contract::{Frames, PageModel};

    let loaders = input
        .trees
        .iter()
        .chain(input.frames.values().flatten())
        .map(|tree| {
            (
                (tree.target_id.clone(), tree.frame_id.clone()),
                "fixture-loader".to_owned(),
            )
        })
        .collect();
    let tracked = crate::outline::build::outline_with_origins(input, Some(&loaders));
    let mut tokens = HashMap::new();
    let mut builder = ModelBuilder {
        input,
        tokens: &mut tokens,
    };
    let model = PageModel {
        tab: String::new(),
        version: 1,
        url: String::new(),
        title: String::new(),
        body: builder.block(tracked.outline.body, NodeId(1), tracked.body),
        dialogs: builder.dialogs(tracked.outline.dialogs, NodeId(2), tracked.dialogs),
        ref_order: Vec::new(),
        frames: Frames {
            stats: tracked.outline.frames,
            skipped: Vec::new(),
        },
        truncated: None,
    };
    let restored = outline_of(&model, |id| {
        let token = tokens.get(&id)?;
        input
            .refs
            .get(&(token.target_id.clone(), token.backend_node_id))
            .map(|label| label.ref_text.clone())
    });
    assert_eq!(restored, crate::build_outline(input));
}

#[cfg(test)]
mod tests {
    use tabref_core::contract::{Frames, Item, NodeId, PageModel};

    use super::{ModelBuilder, element_id, outline_of};
    use crate::outline::build::outline_with_origins;
    use crate::outline::test_dom::TestDom;
    use crate::{ElementToken, OutlineInput, RefLabel, build_outline};

    #[test]
    fn flattened_identical_siblings_keep_their_own_tokens() {
        for display in ["block", "contents"] {
            let mut dom = TestDom::new();
            let mut expected_ids = Vec::new();
            for _ in 0..2 {
                let wrapper = dom.element(2, "div", &[], Some(display));
                let paragraph = dom.element(wrapper, "p", &[], Some("block"));
                dom.text(paragraph, "Same text", true);
                expected_ids.push(element_id(
                    &ElementToken {
                        target_id: dom.tree.target_id.clone(),
                        frame_id: dom.tree.frame_id.clone(),
                        loader_id: "L1".into(),
                        backend_node_id: dom.tree.nodes[paragraph].backend_id,
                    },
                    "block",
                ));
            }
            let loaders = [(
                (dom.tree.target_id.clone(), dom.tree.frame_id.clone()),
                "L1".into(),
            )]
            .into();
            let input = OutlineInput {
                trees: vec![dom.tree],
                ..OutlineInput::default()
            };
            let tracked = outline_with_origins(&input, Some(&loaders));
            let mut tokens = Default::default();
            let mut builder = ModelBuilder {
                input: &input,
                tokens: &mut tokens,
            };
            let model = PageModel {
                tab: "T1".into(),
                version: 1,
                url: String::new(),
                title: String::new(),
                body: builder.block(tracked.outline.body, NodeId(1), tracked.body),
                dialogs: builder.dialogs(tracked.outline.dialogs, NodeId(2), tracked.dialogs),
                ref_order: Vec::new(),
                frames: Frames {
                    stats: tracked.outline.frames,
                    skipped: Vec::new(),
                },
                truncated: None,
            };
            let ids: Vec<_> = model
                .body
                .items
                .iter()
                .map(|item| match item {
                    Item::Block(block) => block.id,
                    _ => unreachable!(),
                })
                .collect();
            assert_eq!(ids, expected_ids);
            assert_eq!(outline_of(&model, |_| None), build_outline(&input));
        }
    }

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
        let loaders = [(
            (token.target_id.clone(), token.frame_id.clone()),
            token.loader_id.clone(),
        )]
        .into();
        let tracked = outline_with_origins(&input, Some(&loaders));
        let mut tokens = Default::default();
        let mut builder = ModelBuilder {
            input: &input,
            tokens: &mut tokens,
        };
        let model = PageModel {
            tab: token.target_id.clone(),
            version: 1,
            url: String::new(),
            title: String::new(),
            body: builder.block(tracked.outline.body, NodeId(1), tracked.body),
            dialogs: builder.dialogs(tracked.outline.dialogs, NodeId(2), tracked.dialogs),
            ref_order: Vec::new(),
            frames: Frames {
                stats: tracked.outline.frames,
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
