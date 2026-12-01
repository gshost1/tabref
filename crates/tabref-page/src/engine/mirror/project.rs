use std::collections::{HashMap, HashSet};

use tabref_core::{
    AppError,
    contract::{Block, BlockKind, Control, Item, NodeId, RefNode, StableKey, TabId},
};

use crate::mirror::{Facts, Node, NodeId as DomId, NodeKind};
use crate::outline::text_runs::collapse_run;

use super::{
    MirrorModelStore,
    ax::AxCache,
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
        let mut order = input.ax.order.clone();
        order.retain(|&id| retained(id));
        let mut stack: Vec<_> = input.dom.roots.iter().rev().copied().collect();
        let mut preceding = None;
        while let Some(id) = stack.pop() {
            let Some(node) = input.dom.nodes.get(&id) else {
                continue;
            };
            stack.extend(node.kids.iter().chain(&node.shadow).rev().copied());
            if retained(id) {
                if !known.contains(&id) {
                    let at = preceding
                        .and_then(|prev| order.iter().position(|id| *id == prev))
                        .map_or(0, |index| index + 1);
                    order.insert(at, id);
                }
                preceding = Some(id);
            }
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
        self.ids.iter().find_map(|((dom, kind), value)| {
            (*value == id && matches!(kind, Kind::Block | Kind::Control)).then_some(*dom)
        })
    }

    pub fn block_id(&self, dom: DomId) -> Option<NodeId> {
        self.ids.get(&(dom, Kind::Block)).copied()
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
                Ok(*slot.insert(ids.allocate_frame_id(input.tab, input.frame)?))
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
            result.items.extend(fragment.items);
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
            let value = collapse_run(node.text.as_deref().unwrap_or_default())
                .trim()
                .to_owned();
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
        let control = if let Some(ax) = input.ax.controls.get(&dom) {
            let id = self.id(dom, Kind::Control, input, ids)?;
            let name = ax.name.clone().unwrap_or_default();
            Some(Item::Control(Control {
                id,
                stable: stable(&input.dom.url, &ax.role, &name),
                role: ax.role.clone(),
                name,
                href: node.attrs.get("href").cloned(),
                value: node
                    .properties
                    .value
                    .clone()
                    .or_else(|| ax.value.clone())
                    .filter(|value| !value.is_empty()),
                states: ax.states.clone(),
                options: if tag == "select" {
                    options(node, input.dom)
                } else {
                    vec![]
                },
                clickable: ax.clickable,
                addressable: true,
            }))
        } else {
            None
        };
        if let Some(control) = control.as_ref()
            && !matches!(kind, Some(BlockKind::Cell | BlockKind::HeaderCell))
        {
            return Ok(single(control.clone()));
        }
        let closed_details = tag == "details" && node.properties.open != Some(true);
        let children = if let Some(shadow) = node.shadow {
            vec![shadow]
        } else {
            node.kids.clone()
        };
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
        if let Some(kind) = kind {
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
            if is_dialog {
                block.label = node.attrs.get("aria-label").cloned();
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

fn stable(url: &str, role: &str, name: &str) -> StableKey {
    StableKey {
        key: format!(
            "sk1:{}:{role}:{name}",
            url.split(['?', '#']).next().unwrap_or(url)
        ),
        ambiguous: true,
    }
}

fn block_kind(node: &Node, facts: Option<&Facts>) -> Option<BlockKind> {
    match node.attrs.get("role").map(String::as_str) {
        Some("dialog") => return Some(BlockKind::Dialog),
        Some("alertdialog") => return Some(BlockKind::AlertDialog),
        _ => {}
    }
    let tag = node.tag.as_deref()?;
    Some(match tag {
        "html" | "body" => return None,
        "p" => BlockKind::Paragraph,
        "h1" => BlockKind::Heading(1),
        "h2" => BlockKind::Heading(2),
        "h3" => BlockKind::Heading(3),
        "h4" => BlockKind::Heading(4),
        "h5" => BlockKind::Heading(5),
        "h6" => BlockKind::Heading(6),
        "ol" | "ul" | "dl" => BlockKind::List,
        "li" => BlockKind::ListItem,
        "table" => BlockKind::Table,
        "tr" => BlockKind::Row,
        "td" => BlockKind::Cell,
        "th" => BlockKind::HeaderCell,
        "main" | "nav" | "header" | "footer" | "aside" | "form" | "search" => {
            BlockKind::Landmark(tag.to_owned())
        }
        "dialog" => BlockKind::Dialog,
        "details" => BlockKind::Details,
        "pre" => BlockKind::Pre,
        "iframe" | "frame" => BlockKind::Frame,
        "dt" => BlockKind::Term,
        "dd" => BlockKind::Description,
        "blockquote" => BlockKind::Quote,
        _ if facts.is_some_and(|f| crate::outline::element_kind::is_block_display(&f.display)) => {
            BlockKind::Generic
        }
        _ => return None,
    })
}
