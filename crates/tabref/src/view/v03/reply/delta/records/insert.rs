use tabref_core::contract::{Block, BlockKind, Item, NodeId};

use super::RecordContext;

impl RecordContext<'_> {
    pub(super) fn insertion_cut(
        &self,
        parent: NodeId,
        after: Option<NodeId>,
        item: NodeId,
    ) -> Option<(usize, &str)> {
        if self.insertion_shown(parent, after) {
            return None;
        }
        after
            .and_then(|after| self.cut_for(after, None))
            .or_else(|| {
                self.first_collection_row(parent)
                    .and_then(|row| self.cut_for(row, None))
            })
            .or_else(|| self.cut_for(item, Some(parent)))
    }

    fn insertion_shown(&self, parent: NodeId, after: Option<NodeId>) -> bool {
        if let Some(after) = after {
            return self.shown_at_or_inside(after);
        }
        if self.collection(parent).is_some() {
            return self.first_collection_row(parent).map_or_else(
                || self.shown_at_or_inside(parent),
                |row| self.cursor.shown.ids.contains(&row),
            );
        }
        self.shown_at_or_inside(parent)
    }

    fn collection(&self, id: NodeId) -> Option<&Block> {
        self.old
            .get(&id)
            .and_then(|entry| entry.block)
            .filter(|block| matches!(block.kind, BlockKind::List | BlockKind::Table))
    }

    fn first_collection_row(&self, parent: NodeId) -> Option<NodeId> {
        self.collection(parent)?.items.iter().find_map(|item| {
            let Item::Block(row) = item else { return None };
            match row.kind {
                BlockKind::ListItem => Some(row.id),
                BlockKind::Row
                    if !row.items.iter().all(
                        |cell| matches!(cell, Item::Block(cell) if cell.kind == BlockKind::HeaderCell),
                    ) =>
                {
                    Some(row.id)
                }
                _ => None,
            }
        })
    }

    fn shown_at_or_inside(&self, id: NodeId) -> bool {
        self.cursor.shown.ids.contains(&id)
            || self
                .old
                .get(&id)
                .and_then(|entry| entry.item)
                .is_some_and(|item| item_has_shown(item, &self.cursor.shown.ids))
    }
}

fn item_has_shown(item: &Item, shown: &[NodeId]) -> bool {
    shown.contains(&item.id())
        || matches!(item, Item::Block(block) if block.items.iter().any(|item| item_has_shown(item, shown)))
}
