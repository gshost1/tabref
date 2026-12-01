use std::collections::{BTreeMap, HashMap};

use crate::{Block, BlockKind, ElementToken, Item};

pub(crate) type Loaders = HashMap<(String, String), String>;

#[derive(Default)]
pub(crate) struct BlockOrigin {
    pub(crate) token: Option<ElementToken>,
    pub(crate) items: BTreeMap<usize, ItemOrigin>,
}

pub(crate) enum ItemOrigin {
    Block(BlockOrigin),
    Node(ElementToken),
}

pub(crate) struct TrackedBlock {
    pub(crate) block: Block,
    pub(crate) origin: BlockOrigin,
}

impl TrackedBlock {
    pub(crate) fn new(kind: BlockKind, token: Option<ElementToken>) -> Self {
        Self {
            block: Block::new(kind),
            origin: BlockOrigin {
                token,
                ..BlockOrigin::default()
            },
        }
    }

    pub(crate) fn push(&mut self, item: Item, origin: Option<ItemOrigin>) {
        if let Some(origin) = origin {
            self.origin.items.insert(self.block.items.len(), origin);
        }
        self.block.items.push(item);
    }

    pub(crate) fn push_child(&mut self, child: Self) {
        let has_provenance = child.origin.token.is_some() || !child.origin.items.is_empty();
        self.push(
            Item::Block(child.block),
            has_provenance.then_some(ItemOrigin::Block(child.origin)),
        );
    }

    pub(crate) fn push_nonempty(&mut self, mut child: Self) {
        if child.block.is_empty() {
            return;
        }
        let mut index = 0;
        let mut kept = BTreeMap::new();
        let mut count = 0;
        child.block.items.retain(|item| {
            let origin = child.origin.items.remove(&index);
            index += 1;
            if matches!(item, Item::Block(inner) if inner.is_empty()) {
                return false;
            }
            if let Some(origin) = origin {
                kept.insert(count, origin);
            }
            count += 1;
            true
        });
        child.origin.items = kept;
        if let [Item::Block(inner)] = child.block.items.as_slice() {
            let take_inner = child.block.kind == BlockKind::Generic && child.block.label.is_none();
            if take_inner || (inner.kind == BlockKind::Generic && inner.label.is_none()) {
                let mut inner = child.take_only_child();
                if take_inner {
                    if inner.block.key.is_none() {
                        inner.block.key = child.block.key;
                    }
                    self.push_child(inner);
                    return;
                }
                child.block.items = inner.block.items;
                child.origin.items = inner.origin.items;
            }
        }
        self.push_child(child);
    }

    pub(crate) fn flatten_root(&mut self) {
        while matches!(self.block.items.as_slice(), [Item::Block(inner)] if inner.kind == BlockKind::Generic)
        {
            let inner = self.take_only_child();
            self.block.items = inner.block.items;
            self.origin.items = inner.origin.items;
            self.origin.token = inner.origin.token.or(self.origin.token.take());
        }
    }

    fn take_only_child(&mut self) -> Self {
        let Some(Item::Block(block)) = self.block.items.pop() else {
            unreachable!()
        };
        let origin = match self.origin.items.remove(&0) {
            Some(ItemOrigin::Block(origin)) => origin,
            _ => BlockOrigin::default(),
        };
        Self { block, origin }
    }
}
