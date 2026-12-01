use std::collections::{HashMap, HashSet};

use tabref_core::{
    AppError,
    contract::{Block, BlockKind, Control, Item, NodeId, RefNode, TabId},
};

use crate::mirror::{Facts, Node, NodeId as DomId, NodeKind};
use crate::outline::text_runs::collapse_run;

use super::{
    MirrorModelStore,
    ax::AxCache,
    block_kind::{block_kind, flat_children},
    dom_control::stable,
    options::options,
    replay::{FrameDom, Impact},
};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Kind {
    Block,
    Control,
    Text,
    Break,
}

#[derive(Default)]
pub(super) struct Projection {
    ids: HashMap<(DomId, Kind), NodeId>,
    origins: HashMap<NodeId, DomId>,
    fragments: HashMap<DomId, Fragment>,
}

#[derive(Default, Clone)]
pub(super) struct Fragment {
    pub items: Vec<Item>,
    pub dialogs: Vec<Item>,
}

pub(super) type RefEntry = (DomId, Option<RefNode>);

pub(super) struct Input<'a> {
    pub tab: &'a TabId,
    pub frame: &'a str,
    pub dom: &'a FrameDom,
    pub facts: &'a HashMap<DomId, Facts>,
    pub ax: &'a AxCache,
}

impl Projection {
    pub fn invalidate(
        &mut self,
        input: &Input<'_>,
        impact: &Impact,
        changed_ax: &[DomId],
        ids: &mut MirrorModelStore,
    ) {
        for dom_id in &impact.removed {
            self.fragments.remove(dom_id);
            for kind in [Kind::Block, Kind::Control, Kind::Text, Kind::Break] {
                if let Some(id) = self.ids.remove(&(*dom_id, kind)) {
                    self.origins.remove(&id);
                    ids.retire_id(input.tab, id);
                }
            }
        }
        let mut invalidated = HashSet::new();
        for id in impact.touched.iter().chain(&impact.added).chain(changed_ax) {
            let mut at = Some(*id);
            while let Some(id) = at {
                if !invalidated.insert(id) {
                    break;
                }
                self.fragments.remove(&id);
                if let Some(shadow) = input.dom.nodes.get(&id).and_then(|node| node.shadow) {
                    for child in input.dom.descendants([shadow]) {
                        self.fragments.remove(&child);
                    }
                }
                at = input.dom.parents.get(&id).copied();
            }
        }
    }

    pub fn project(
        &mut self,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
    ) -> Result<Fragment, AppError> {
        self.children(input.dom.roots.iter().copied(), input, ids, 0)
    }

    pub fn refs(
        &mut self,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
    ) -> Result<Vec<RefEntry>, AppError> {
        let known: HashSet<_> = input.ax.order.iter().copied().collect();
        let retained = |id| {
            input.ax.controls.contains_key(&id)
                || input
                    .dom
                    .nodes
                    .get(&id)
                    .is_some_and(|node| matches!(node.tag.as_deref(), Some("iframe" | "frame")))
        };
        let mut added_after = HashMap::<_, Vec<_>>::new();
        let mut stack: Vec<_> = input.dom.roots.iter().rev().copied().collect();
        let mut preceding = None;
        while let Some(id) = stack.pop() {
            let Some(node) = input.dom.nodes.get(&id) else {
                continue;
            };
            stack.extend(flat_children(node).into_iter().rev());
            if retained(id) {
                if known.contains(&id) {
                    preceding = Some(id);
                } else {
                    added_after.entry(preceding).or_default().push(id);
                }
            }
        }
        let mut order = added_after.remove(&None).unwrap_or_default();
        for id in input.ax.order.iter().copied().filter(|&id| retained(id)) {
            order.push(id);
            order.extend(added_after.remove(&Some(id)).into_iter().flatten());
        }
        order
            .into_iter()
            .map(|dom| {
                let node = if let Some(ax) = input.ax.controls.get(&dom) {
                    Some(RefNode {
                        id: self.id(dom, Kind::Control, input, ids)?,
                        role: ax.role.clone(),
                        name: ax.name.clone().filter(|name| !name.is_empty()),
                    })
                } else {
                    None
                };
                Ok((dom, node))
            })
            .collect()
    }

    pub fn origin(&self, id: NodeId) -> Option<DomId> {
        self.origins.get(&id).copied()
    }

    pub fn block_id(&self, dom: DomId) -> Option<NodeId> {
        self.ids.get(&(dom, Kind::Block)).copied()
    }

    pub fn control_id(&self, dom: DomId) -> Option<NodeId> {
        self.ids.get(&(dom, Kind::Control)).copied()
    }

    fn id(
        &mut self,
        dom: DomId,
        kind: Kind,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
    ) -> Result<NodeId, AppError> {
        match self.ids.entry((dom, kind)) {
            std::collections::hash_map::Entry::Occupied(id) => Ok(*id.get()),
            std::collections::hash_map::Entry::Vacant(slot) => {
                let id = *slot.insert(ids.allocate_frame_id(input.tab, input.frame)?);
                if matches!(kind, Kind::Block | Kind::Control) {
                    self.origins.insert(id, dom);
                }
                Ok(id)
            }
        }
    }

    fn children(
        &mut self,
        children: impl Iterator<Item = DomId>,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
        depth: usize,
    ) -> Result<Fragment, AppError> {
        let mut result = Fragment::default();
        for child in children {
            let fragment = self.visit(child, input, ids, depth + 1)?;
            for item in fragment.items {
                super::block_kind::push_item(&mut result.items, item);
            }
            result.dialogs.extend(fragment.dialogs);
        }
        Ok(result)
    }

    fn visit(
        &mut self,
        dom: DomId,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
        depth: usize,
    ) -> Result<Fragment, AppError> {
        if let Some(cached) = self.fragments.get(&dom) {
            return Ok(cached.clone());
        }
        let Some(node) = input.dom.nodes.get(&dom).filter(|_| depth <= 256) else {
            return Ok(Fragment::default());
        };
        let result = self.build(node, input, ids, depth)?;
        if !matches!(node.tag.as_deref(), Some("html" | "body"))
            && block_kind(node, input.facts.get(&dom)).is_some()
        {
            self.fragments.insert(dom, result.clone());
        }
        Ok(result)
    }

    fn build(
        &mut self,
        node: &Node,
        input: &Input<'_>,
        ids: &mut MirrorModelStore,
        depth: usize,
    ) -> Result<Fragment, AppError> {
        let dom = node.id;
        if node.k == NodeKind::Text {
            let value = collapse_run(node.text.as_deref().unwrap_or_default());
            return if value.is_empty() {
                Ok(Fragment::default())
            } else {
                Ok(single(Item::Text {
                    id: self.id(dom, Kind::Text, input, ids)?,
                    text: value,
                }))
            };
        }
        let facts = input.facts.get(&dom);
        let tag = node.tag.as_deref().unwrap_or_default();
        if matches!(
            tag,
            "head"
                | "script"
                | "style"
                | "noscript"
                | "template"
                | "meta"
                | "link"
                | "title"
                | "option"
                | "optgroup"
        ) || facts.is_some_and(|f| {
            f.display == "none" || f.visibility != "visible" || f.content_visibility == "hidden"
        }) || node.attrs.contains_key("hidden") && facts.is_none()
            || node
                .attrs
                .get("aria-hidden")
                .is_some_and(|value| value == "true")
            || tag == "dialog" && node.properties.open != Some(true)
        {
            return Ok(Fragment::default());
        }
        if tag == "br" {
            return Ok(single(Item::Break {
                id: self.id(dom, Kind::Break, input, ids)?,
            }));
        }
        let kind = block_kind(node, facts);
        let control = if let Some(ax) = input.ax.controls.get(&dom).filter(|ax| ax.role != "cell") {
            let id = self.id(dom, Kind::Control, input, ids)?;
            let name = super::block_kind::control_name(node, input.dom, ax);
            let options = if tag == "select" {
                options(node, input.dom)
            } else {
                vec![]
            };
            Some(Item::Control(Control {
                id,
                stable: stable(&input.dom.url, &ax.role, &name),
                role: ax.role.clone(),
                name,
                href: node
                    .attrs
                    .get("href")
                    .filter(|href| {
                        !href
                            .trim_start()
                            .to_ascii_lowercase()
                            .starts_with("javascript:")
                    })
                    .map(|href| crate::outline::url_resolve::resolve_href(&input.dom.url, href)),
                value: super::password::control_value(node, ax, &options),
                states: super::dom_control::states(
                    node,
                    input
                        .dom
                        .parents
                        .get(&dom)
                        .and_then(|id| input.dom.nodes.get(id)),
                    ax,
                ),
                options,
                clickable: ax.clickable,
                addressable: true,
            }))
        } else if let Some(control) =
            super::dom_control::inert_control(input.dom, dom, node, input.ax.modal)
        {
            Some(Item::Control(super::dom_control::project_inert(
                control,
                self.id(dom, Kind::Control, input, ids)?,
                node,
                input.dom,
            )))
        } else {
            None
        };
        if let Some(control) = control.as_ref()
            && !matches!(kind, Some(BlockKind::Cell | BlockKind::HeaderCell))
        {
            return Ok(single(control.clone()));
        }
        let closed_details = tag == "details" && node.properties.open != Some(true);
        let children = flat_children(node);
        let mut result = self.children(
            children.into_iter().filter(|id| {
                !closed_details
                    || input
                        .dom
                        .nodes
                        .get(id)
                        .is_some_and(|node| node.tag.as_deref() == Some("summary"))
            }),
            input,
            ids,
            depth,
        )?;
        if let Some(control) = control {
            result.items.insert(0, control);
        }
        if let [Item::Block(only)] = result.items.as_mut_slice()
            && only.kind == BlockKind::Generic
            && only.label.is_none()
            && !matches!(kind, Some(BlockKind::Frame))
        {
            result.items = std::mem::take(&mut only.items);
        } else if kind == Some(BlockKind::Generic)
            && matches!(result.items.as_slice(), [Item::Block(_)])
        {
            return Ok(result);
        }
        if let Some(kind) = kind {
            super::block_kind::trim_runs(&mut result.items);
            if result.items.is_empty()
                && !matches!(
                    kind,
                    BlockKind::Frame | BlockKind::Dialog | BlockKind::AlertDialog
                )
            {
                return Ok(result);
            }
            let is_dialog = matches!(kind, BlockKind::Dialog | BlockKind::AlertDialog);
            let mut block = empty_block(self.id(dom, Kind::Block, input, ids)?, kind);
            block.items = std::mem::take(&mut result.items);
            if is_dialog || matches!(block.kind, BlockKind::Landmark(_)) {
                block.label = super::block_kind::label(node, input.dom);
            }
            if is_dialog {
                block.stable = block
                    .label
                    .as_ref()
                    .map(|label| stable(&input.dom.url, "dialog", label));
                result.dialogs.push(Item::Block(block));
            } else {
                result.items.push(Item::Block(block));
            }
        }
        Ok(result)
    }
}

pub(super) fn empty_block(id: NodeId, kind: BlockKind) -> Block {
    Block {
        id,
        kind,
        items: vec![],
        key: None,
        label: None,
        stable: None,
        rows_below: None,
    }
}

fn single(item: Item) -> Fragment {
    Fragment {
        items: vec![item],
        dialogs: vec![],
    }
}
