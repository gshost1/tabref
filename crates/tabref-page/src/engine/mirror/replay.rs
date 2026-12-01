use std::collections::{HashMap, HashSet};

use tabref_core::AppError;

use crate::mirror::{Batch, Dump, Node, NodeId, NodeKind, Record, Subtree, VisibilityFact};

pub struct FrameDom {
    pub doc: String,
    pub seq: u64,
    pub url: String,
    pub title: String,
    pub roots: Vec<NodeId>,
    pub nodes: HashMap<NodeId, Node>,
    pub parents: HashMap<NodeId, NodeId>,
    pub nodes_left: usize,
    pub opaque: HashSet<NodeId>,
}

#[derive(Debug, Default)]
pub struct Impact {
    pub touched: HashSet<NodeId>,
    pub removed: HashSet<NodeId>,
    pub added: HashSet<NodeId>,
    pub uncovered: u32,
    pub subtree: HashSet<NodeId>,
    pub whole_document: bool,
    pub visibility: Vec<VisibilityFact>,
}

impl FrameDom {
    pub fn new(dump: Dump) -> Self {
        let mut parents = HashMap::new();
        parents.extend(dump.roots.iter().map(|id| (*id, 0)));
        for node in &dump.nodes {
            parents.extend(children(node).map(|id| (id, node.id)));
        }
        Self {
            doc: dump.doc,
            seq: dump.seq,
            url: dump.url,
            title: dump.title,
            roots: dump.roots,
            nodes: dump
                .nodes
                .into_iter()
                .map(|mut node| {
                    node.mask_password();
                    (node.id, node)
                })
                .collect(),
            parents,
            nodes_left: dump.nodes_left,
            opaque: dump.opaque.into_iter().collect(),
        }
    }

    pub fn replay(&mut self, batch: Batch) -> Result<Option<Impact>, AppError> {
        if batch.doc != self.doc || batch.seq <= self.seq {
            return Ok(None);
        }
        let mut impact = Impact::default();
        for record in batch.records {
            match record {
                Record::Children {
                    target,
                    added,
                    removed,
                    prev,
                } => {
                    impact.whole_document |= self.in_stylesheet(target)
                        || added.iter().flat_map(|tree| &tree.nodes).any(stylesheet)
                        || self
                            .descendants(removed.iter().copied())
                            .into_iter()
                            .any(|id| self.nodes.get(&id).is_some_and(stylesheet));
                    self.edit_children(target, added, (removed, prev), &mut impact)?;
                }
                Record::Attr { id, name, value } => {
                    if matches!(
                        name.as_str(),
                        "class"
                            | "style"
                            | "hidden"
                            | "inert"
                            | "open"
                            | "aria-hidden"
                            | "disabled"
                    ) {
                        impact.subtree.insert(id);
                    }
                    impact.whole_document |= self.in_stylesheet(id);
                    self.edit(id, &mut impact, |node| {
                        if let Some(value) = value {
                            node.attrs.insert(name, value);
                        } else {
                            node.attrs.remove(&name);
                        }
                    });
                }
                Record::Text { id, text } => {
                    impact.whole_document |= self.in_stylesheet(id);
                    self.edit(id, &mut impact, |node| node.text = Some(text));
                }
                Record::Prop { id, properties } => {
                    if self
                        .nodes
                        .get(&id)
                        .is_some_and(|node| node.properties.open != properties.open)
                    {
                        impact.subtree.insert(id);
                    }
                    self.edit(id, &mut impact, |node| node.properties = properties);
                }
                Record::Facts { changed } => impact.visibility.extend(changed),
            }
        }
        for id in &impact.removed {
            if !self.nodes.contains_key(id) {
                self.opaque.remove(id);
            }
        }
        self.seq = batch.seq;
        if self.url != batch.url {
            self.url = batch.url;
            impact.whole_document = true;
        }
        self.title = batch.title;
        Ok(Some(impact))
    }

    pub fn descendants(&self, roots: impl IntoIterator<Item = NodeId>) -> HashSet<NodeId> {
        let mut result = HashSet::new();
        let mut stack: Vec<_> = roots.into_iter().collect();
        while let Some(id) = stack.pop() {
            if result.insert(id) {
                if id == 0 {
                    stack.extend(self.roots.iter().copied());
                } else if let Some(node) = self.nodes.get(&id) {
                    stack.extend(children(node));
                }
            }
        }
        result
    }

    fn in_stylesheet(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(stylesheet)
            || self
                .parents
                .get(&id)
                .and_then(|id| self.nodes.get(id))
                .is_some_and(stylesheet)
    }

    fn edit(&mut self, id: NodeId, impact: &mut Impact, edit: impl FnOnce(&mut Node)) {
        if let Some(node) = self.nodes.get_mut(&id) {
            edit(node);
            node.mask_password();
            impact.touched.insert(id);
        } else {
            self.unknown(impact);
        }
    }

    fn unknown(&self, impact: &mut Impact) {
        if self.nodes_left != 0 {
            impact.uncovered = impact.uncovered.saturating_add(1);
        }
    }

    fn edit_children(
        &mut self,
        target: NodeId,
        added: Vec<Subtree>,
        (removed, prev): (Vec<NodeId>, Option<NodeId>),
        impact: &mut Impact,
    ) -> Result<(), AppError> {
        if target != 0 && !self.nodes.contains_key(&target) {
            self.unknown(impact);
            return Ok(());
        }
        impact.touched.insert(target);
        for id in removed {
            if self.parents.get(&id) == Some(&target) {
                let kids = self.kids_mut(target)?;
                kids.retain(|child| *child != id);
                if let Some(node) = self.nodes.get_mut(&target)
                    && node.shadow == Some(id)
                {
                    node.shadow = None;
                }
                self.remove_subtree(id, impact);
            } else {
                self.unknown(impact);
            }
        }
        let mut offset = match prev {
            None => 0,
            Some(prev) => {
                let Some(index) = self.kids_mut(target)?.iter().position(|id| *id == prev) else {
                    if self.nodes_left != 0 {
                        self.unknown(impact);
                        return Ok(());
                    }
                    return Err(AppError::internal(
                        "Mirror batch has an invalid child anchor",
                    ));
                };
                index + 1
            }
        };
        for tree in added {
            let root = tree.root;
            let Some(node) = tree.nodes.first().filter(|node| node.id == root) else {
                return Err(AppError::internal("Mirror subtree is missing its root"));
            };
            if node.k == NodeKind::Shadow {
                let Some(host) = self.nodes.get_mut(&target) else {
                    return Err(AppError::internal("Mirror shadow root is missing its host"));
                };
                if let Some(old) = host.shadow.replace(root) {
                    self.remove_subtree(old, impact);
                }
            } else {
                self.kids_mut(target)?.insert(offset, root);
                offset += 1;
            }
            self.parents.insert(root, target);
            for mut node in tree.nodes {
                node.mask_password();
                let id = node.id;
                if self.nodes.contains_key(&id) {
                    return Err(AppError::internal("Mirror added a still-live node"));
                }
                self.parents
                    .extend(children(&node).map(|child| (child, id)));
                self.nodes.insert(id, node);
                impact.added.insert(id);
            }
        }
        Ok(())
    }

    fn kids_mut(&mut self, target: NodeId) -> Result<&mut Vec<NodeId>, AppError> {
        if target == 0 {
            return Ok(&mut self.roots);
        }
        self.nodes
            .get_mut(&target)
            .map(|node| &mut node.kids)
            .ok_or_else(|| AppError::internal("Mirror batch is missing its child-list parent"))
    }

    fn remove_subtree(&mut self, root: NodeId, impact: &mut Impact) {
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                self.parents.remove(&id);
                impact.removed.insert(id);
                todo.extend(children(&node));
            }
        }
    }
}

fn stylesheet(node: &Node) -> bool {
    matches!(node.tag.as_deref(), Some("style" | "link"))
}

fn children(node: &Node) -> impl Iterator<Item = NodeId> + '_ {
    node.kids.iter().copied().chain(node.shadow)
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
