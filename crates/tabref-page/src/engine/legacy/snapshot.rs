use std::collections::{BTreeMap, HashMap};

use tabref_core::capability::CLICK;
use tabref_core::contract::{Deadline, Frames, Look, NodeId, PageModel, RefNode, Since, TabId};
use tabref_core::{AppError, is_ref_able};

use super::LegacyEngine;
use super::id::{element_id, hash};
use super::model::{dialogs, model_block};
use crate::{
    DomTree, ElementToken, OutlineInput, PageInfo, PageSession, RefLabel, WebSnapshot,
    build_outline, build_outline_at, capture_dom, frame_owner_in, parse_capture, read_viewport,
    snapshot_page_within_budget,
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
    ref_order: Vec<RefNode>,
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
        root: Option<NodeId>,
        since: Option<u64>,
        deadline: Deadline,
    ) -> Result<Look, AppError> {
        let capture = self.capture(tab, deadline)?;
        let info = PageInfo::read(self.connection, tab, deadline)?;
        let doc = capture
            .snapshot
            .preorder()
            .into_iter()
            .find_map(|(_, origin)| {
                let origin = origin.filter(|origin| origin.target_id == *tab)?;
                Some(format!("{tab}:{}:{}", origin.frame_id, origin.loader_id))
            })
            .unwrap_or_else(|| tab.clone());
        let (outline, body_id) = match root {
            Some(id) => {
                let token = capture.tokens.get(&id).ok_or_else(super::stale_ref)?;
                let outline =
                    build_outline_at(&capture.input, &token.target_id, token.backend_node_id)
                        .ok_or_else(super::stale_ref)?;
                (outline, element_id(token, "block"))
            }
            None => (build_outline(&capture.input), hash(&format!("{doc}:body"))),
        };
        self.version += 1;
        self.tokens.insert(tab.clone(), capture.tokens);
        Ok(Look {
            model: PageModel {
                tab: tab.clone(),
                version: self.version,
                url: info.url,
                title: info.title,
                body: model_block(outline.body, body_id),
                dialogs: dialogs(outline.dialogs, hash(&format!("{doc}:dialogs"))),
                ref_order: capture.ref_order,
                frames: Frames {
                    stats: outline.frames,
                    skipped: capture.snapshot.skipped_frames,
                },
                truncated: None,
            },
            since: since.map(|_| Since::Gone),
        })
    }
}

impl Capture {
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
