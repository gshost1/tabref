use std::collections::{BTreeMap, HashMap, HashSet};

use tabref_cdp::list_frames;
use tabref_core::capability::CLICK;
use tabref_core::contract::{
    Block, Deadline, Frames, Item, Look, NodeId, PageModel, RefNode, Since, TabId,
};
use tabref_core::{AppError, is_ref_able, state};

use super::LegacyEngine;
use super::id::{element_id, hash};
use super::model::{ModelBuilder, add_verified_focus};
use crate::outline::build::{OutlineWithOrigins, outline_at_with_origins, outline_with_origins};
use crate::outline::outline_builder::Loaders;
use crate::{
    DomTree, ElementToken, OutlineInput, PageInfo, PageSession, RefLabel, WebSnapshot, capture_dom,
    frame_owner_in, parse_capture, read_viewport, snapshot_page_within_budget,
};

const INPUT_ROLES: &[&str] = &[
    "textfield",
    "combobox",
    "checkbox",
    "radiobutton",
    "listbox",
    "switch",
    "button",
];

pub(super) struct Capture {
    pub(super) snapshot: WebSnapshot,
    pub(super) input: OutlineInput,
    pub(super) tokens: HashMap<NodeId, ElementToken>,
    pub(super) ref_order: Vec<RefNode>,
}

impl LegacyEngine<'_> {
    pub(super) fn capture(&mut self, tab: &TabId, deadline: Deadline) -> Result<Capture, AppError> {
        let page = self.attach(tab, deadline)?;
        let snapshot = snapshot_page_within_budget(self.connection, &page, deadline)?;
        let (mut capture, frame_targets) = Capture::new(snapshot);
        let trees = self.dom(&capture.snapshot, &page, deadline)?;
        let viewport = read_viewport(self.connection, &page, deadline).unwrap_or([1280.0, 800.0]);
        for (target, asks_input) in frame_targets {
            if target == *tab {
                continue;
            }
            let Ok(Some(owner)) = frame_owner_in(self.connection, &page, &target, deadline) else {
                continue;
            };
            if !asks_input && !is_large(&trees, owner, viewport) {
                continue;
            }
            let dom = if let Some(dom) = capture.snapshot.dom_captures.get(&target) {
                parse_capture(dom, &target)
            } else {
                if capture
                    .snapshot
                    .skipped_frames
                    .iter()
                    .any(|frame| frame.frame_id == target)
                {
                    continue;
                }
                let Ok(child) = self.attach(&target, deadline) else {
                    continue;
                };
                let Ok(dom) = self.dom(&capture.snapshot, &child, deadline) else {
                    continue;
                };
                dom
            };
            capture.input.frames.insert((tab.clone(), owner), dom);
        }
        capture.input.trees = trees;
        capture.input.viewport = viewport;
        Ok(capture)
    }

    fn dom(
        &mut self,
        snapshot: &WebSnapshot,
        page: &PageSession,
        deadline: Deadline,
    ) -> Result<Vec<DomTree>, AppError> {
        if let Some(dom) = snapshot.dom_captures.get(&page.target_id) {
            Ok(parse_capture(dom, &page.target_id))
        } else {
            capture_dom(self.connection, page, deadline)
        }
    }

    pub(super) fn read_model(
        &mut self,
        tab: &TabId,
        root: Option<&ElementToken>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError> {
        self.model_from_capture(tab, (root, since), deadline, |_| {})
    }

    pub(in crate::engine) fn verify_model(
        &mut self,
        tab: &TabId,
        opaque: &HashSet<(String, i64)>,
        deadline: Deadline,
    ) -> Result<PageModel, AppError> {
        let mut focused = HashSet::new();
        let mut model = self
            .model_from_capture(tab, (None, None), deadline, |capture| {
                super::super::mirror::password::mask_capture(&mut capture.input);
                for (&id, token) in &capture.tokens {
                    if capture
                        .input
                        .refs
                        .get(&(token.target_id.clone(), token.backend_node_id))
                        .is_some_and(|label| label.states.iter().any(|state| state == "focused"))
                    {
                        focused.insert(id);
                    }
                }
                let mut hidden_refs = HashSet::new();
                for tree in capture
                    .input
                    .trees
                    .iter_mut()
                    .chain(capture.input.frames.values_mut().flatten())
                {
                    for index in 0..tree.nodes.len() {
                        if opaque.contains(&(tree.frame_id.clone(), tree.nodes[index].backend_id)) {
                            let mut pending = std::mem::take(&mut tree.nodes[index].children);
                            while let Some(child) = pending.pop().and_then(|i| tree.nodes.get(i)) {
                                if hidden_refs.insert((tree.frame_id.clone(), child.backend_id)) {
                                    pending.extend(child.children.iter().copied());
                                }
                            }
                        }
                    }
                }
                capture.ref_order.retain(|entry| {
                    capture.tokens.get(&entry.id).is_none_or(|token| {
                        !hidden_refs.contains(&(token.frame_id.clone(), token.backend_node_id))
                    })
                });
            })?
            .model;
        add_verified_focus(&mut model.body, &focused);
        add_verified_focus(&mut model.dialogs, &focused);
        let mut blocks = Vec::new();
        let mut collect = |block: &mut Block| blocks.push(block.id);
        super::super::rows::visit(&mut model.body, &mut collect);
        super::super::rows::visit(&mut model.dialogs, &mut collect);
        let mut counts = HashMap::new();
        for id in blocks {
            let Some(token) = self
                .tokens
                .get(tab)
                .and_then(|tokens| tokens.get(&id))
                .cloned()
            else {
                continue;
            };
            let page = self.attach(&token.target_id, deadline)?;
            let count = crate::act::remote_element::call_on_element(
                self.connection,
                &page,
                &token,
                crate::act::element_call::ElementCall {
                    function: super::super::rows::COUNT,
                    arguments: vec![],
                },
                deadline,
            )?;
            if let Some(count) = count.as_u64().and_then(|count| u32::try_from(count).ok()) {
                counts.insert(id, count);
            }
        }
        let mut set = |block: &mut Block| block.rows_below = counts.get(&block.id).copied();
        super::super::rows::visit(&mut model.body, &mut set);
        super::super::rows::visit(&mut model.dialogs, &mut set);
        Ok(model)
    }

    fn model_from_capture(
        &mut self,
        tab: &TabId,
        (root, since): (Option<&ElementToken>, Option<u64>),
        deadline: Deadline,
        prepare: impl FnOnce(&mut Capture),
    ) -> Result<Look, AppError> {
        let mut capture = self.capture(tab, deadline)?;
        prepare(&mut capture);
        let info = PageInfo::read(self.connection, tab, deadline)?;
        let loaders = self.read_loaders(&capture, deadline);
        let doc = capture
            .input
            .trees
            .first()
            .and_then(|tree| {
                let loader = loaders.get(&(tab.clone(), tree.frame_id.clone()))?;
                Some(format!("{tab}:{}:{loader}", tree.frame_id))
            })
            .unwrap_or_else(|| tab.clone());
        let tracked = match root {
            Some(token) => outline_at_with_origins(
                &capture.input,
                &token.target_id,
                token.backend_node_id,
                Some(&loaders),
            )
            .ok_or_else(|| {
                crate::act::element_errors::stale(token, "the node is absent from the outline")
            })?,
            None => outline_with_origins(&capture.input, Some(&loaders)),
        };
        let (mut body, mut dialogs, stats) = capture.convert(tracked, &doc);
        let focused: HashSet<_> = capture
            .snapshot
            .preorder()
            .into_iter()
            .filter(|(node, _)| state::has_state(&node.presentation.states, state::FOCUSED))
            .filter_map(|(_, origin)| {
                origin.map(|origin| (origin.target_id.as_str(), origin.backend_node_id))
            })
            .collect();
        self.version += 1;
        let mut non_elements = HashSet::new();
        index_model_nodes(&mut body, &capture.tokens, &focused, &mut non_elements);
        index_model_nodes(&mut dialogs, &capture.tokens, &focused, &mut non_elements);
        self.non_elements.insert(tab.clone(), non_elements);
        self.identities
            .insert(tab.clone(), identities(&capture.ref_order));
        self.tokens.insert(tab.clone(), capture.tokens);
        Ok(Look {
            model: PageModel {
                tab: tab.clone(),
                version: self.version,
                url: info.url,
                title: info.title,
                body,
                dialogs,
                ref_order: capture.ref_order,
                frames: Frames {
                    stats,
                    skipped: capture.snapshot.skipped_frames,
                },
                truncated: None,
            },
            since: since.map(|_| Since::Gone),
        })
    }

    pub(super) fn read_loaders(&mut self, capture: &Capture, deadline: Deadline) -> Loaders {
        let mut loaders: Loaders = capture
            .snapshot
            .origins
            .iter()
            .flatten()
            .map(|origin| {
                (
                    (origin.target_id.clone(), origin.frame_id.clone()),
                    origin.loader_id.clone(),
                )
            })
            .collect();
        let mut queried = std::collections::HashSet::new();
        for tree in capture
            .input
            .trees
            .iter()
            .chain(capture.input.frames.values().flatten())
        {
            let key = (tree.target_id.clone(), tree.frame_id.clone());
            if !loaders.contains_key(&key)
                && queried.insert(&tree.target_id)
                && let Ok(page) = self.attach(&tree.target_id, deadline)
                && let Ok(frames) = list_frames(self.connection, &page, deadline)
            {
                for frame in frames
                    .into_iter()
                    .filter(|frame| !frame.loader_id.is_empty())
                {
                    loaders
                        .entry((page.target_id.clone(), frame.frame_id))
                        .or_insert(frame.loader_id);
                }
            }
        }
        loaders
    }
}

pub(super) fn identities(ref_order: &[RefNode]) -> HashMap<NodeId, (String, Option<String>)> {
    ref_order
        .iter()
        .map(|node| (node.id, (node.role.clone(), node.name.clone())))
        .collect()
}

fn index_model_nodes(
    block: &mut Block,
    tokens: &HashMap<NodeId, ElementToken>,
    focused: &HashSet<(&str, i64)>,
    ids: &mut HashSet<NodeId>,
) {
    if !tokens.contains_key(&block.id) {
        ids.insert(block.id);
    }
    for item in &mut block.items {
        match item {
            Item::Block(child) => index_model_nodes(child, tokens, focused, ids),
            Item::Text { id, .. } | Item::Break { id } => {
                ids.insert(*id);
            }
            Item::Control(control) => {
                if tokens.get(&control.id).is_some_and(|token| {
                    focused.contains(&(token.target_id.as_str(), token.backend_node_id))
                }) {
                    control.states.insert(0, state::FOCUSED.to_owned());
                }
            }
        }
    }
}

impl Capture {
    fn convert(
        &mut self,
        tracked: OutlineWithOrigins,
        doc: &str,
    ) -> (
        tabref_core::contract::Block,
        tabref_core::contract::Block,
        crate::FrameStats,
    ) {
        let mut builder = ModelBuilder {
            input: &self.input,
            tokens: &mut self.tokens,
        };
        (
            builder.block(
                tracked.outline.body,
                hash(&format!("{doc}:body")),
                tracked.body,
            ),
            builder.dialogs(
                tracked.outline.dialogs,
                hash(&format!("{doc}:dialogs")),
                tracked.dialogs,
            ),
            tracked.outline.frames,
        )
    }

    pub(super) fn new(snapshot: WebSnapshot) -> (Self, BTreeMap<String, bool>) {
        let mut input = OutlineInput::default();
        let mut frame_targets = BTreeMap::new();
        let mut ref_order = Vec::new();
        let mut tokens = HashMap::new();
        for (node, _) in snapshot.preorder() {
            if !is_ref_able(node) {
                continue;
            }
            let Some(raw) = node.identity.retained_object.as_deref() else {
                continue;
            };
            let Ok(token) = ElementToken::parse(raw) else {
                continue;
            };
            let id = element_id(&token, "control");
            ref_order.push(RefNode {
                id,
                role: node.role.clone(),
                name: node.identity_name().map(str::to_owned),
            });
            *frame_targets.entry(token.target_id.clone()).or_default() |=
                INPUT_ROLES.contains(&node.role.as_str());
            input.refs.insert(
                (token.target_id.clone(), token.backend_node_id),
                RefLabel {
                    ref_text: raw.to_owned(),
                    role: node.role.clone(),
                    name: node.display_name().map(str::to_owned),
                    value: node.identity.value.clone(),
                    states: node.presentation.states.clone(),
                    clickable: node.role != "cell"
                        && node
                            .presentation
                            .available_actions
                            .iter()
                            .any(|action| action == CLICK),
                },
            );
            tokens.insert(id, token);
        }
        (
            Self {
                snapshot,
                input,
                tokens,
                ref_order,
            },
            frame_targets,
        )
    }
}

fn is_large(trees: &[DomTree], owner: i64, viewport: [f64; 2]) -> bool {
    let area = viewport[0] * viewport[1];
    trees
        .iter()
        .filter_map(|tree| tree.find_backend(owner).and_then(|index| tree.node(index)))
        .filter_map(|node| node.layout.as_ref())
        .any(|layout| area > 0.0 && layout.area() >= area * 0.25)
}
