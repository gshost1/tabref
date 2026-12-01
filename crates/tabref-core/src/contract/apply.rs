use std::{collections::HashSet, error::Error, fmt};

use serde::{Deserialize, Serialize};

use super::changes::{HeaderStage, RecordEdits, check_record_placement};
use super::nested_removal::Removals;
use super::state_order::state_key;
use super::{Block, BlockKind, Change, ChangeSet, Item, NodeId, PageModel};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyError {
    pub index: Option<usize>,
    pub reason: ApplyErrorReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApplyErrorReason {
    Navigated,
    Overflow,
    VersionMismatch { model: u64, from: u64 },
    VersionRegressed { from: u64, to: u64 },
    RecordsWithoutVersionAdvance,
    MetaNotLast,
    TitleOrUrlNotFirst,
    OutOfOrder(NodeId),
    DuplicateRecord(NodeId),
    DuplicateId(NodeId),
    AddedOutsideSubtree(NodeId),
    AddedNodeChanged(NodeId),
    MissingItem(NodeId),
    MissingBlock(NodeId),
    InvalidAnchor(NodeId),
    MoveIntoSelf(NodeId),
    ItemMismatch(NodeId),
    WrongItemKind(NodeId),
    InvalidDialogsKind(NodeId),
    InvalidDialogItem(NodeId),
    TextMismatch(NodeId),
    ValueMismatch(NodeId),
    StateAbsent { id: NodeId, state: String },
    StateAlreadyPresent { id: NodeId, state: String },
    InvalidStateOrder(NodeId),
    NestedRemoval(NodeId),
    TitleMismatch,
    UrlMismatch,
}

impl fmt::Display for ApplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(index) = self.index {
            write!(f, "record {index}: ")?;
        }
        write!(f, "{:?}", self.reason)
    }
}

impl Error for ApplyError {}

/// Replays records in their supplied order. The producer puts dependencies before
/// dependent records, then applies the document-order rule to independent records.
pub fn apply(model: &PageModel, set: &ChangeSet) -> Result<PageModel, ApplyError> {
    use ApplyErrorReason::*;

    let check = if set.navigated {
        Some(Navigated)
    } else if set.overflow {
        Some(Overflow)
    } else if model.version != set.from {
        Some(VersionMismatch {
            model: model.version,
            from: set.from,
        })
    } else if set.to < set.from {
        Some(VersionRegressed {
            from: set.from,
            to: set.to,
        })
    } else if set.to == set.from && !set.records.is_empty() {
        Some(RecordsWithoutVersionAdvance)
    } else {
        None
    };
    if let Some(reason) = check {
        return Err(ApplyError {
            index: None,
            reason,
        });
    }

    let mut removals = Removals::new(model, &set.records);
    let mut model = model.clone();
    let mut seen = HashSet::from([model.body.id]);
    if !seen.insert(model.dialogs.id) {
        return Err(ApplyError {
            index: None,
            reason: DuplicateId(model.dialogs.id),
        });
    }
    let mut added = HashSet::new();
    for item in model.body.items.iter().chain(&model.dialogs.items) {
        register(item, &mut seen, &mut added).map_err(|reason| ApplyError {
            index: None,
            reason,
        })?;
    }
    added.clear();
    let mut edits = RecordEdits::default();
    let mut stage = HeaderStage::default();
    for (index, record) in set.records.iter().enumerate() {
        check_record_placement(record, index, set.records.len(), &mut stage)?;
        edits
            .check(record)
            .and_then(|()| match record {
                Change::Removed { id, .. } => removals.check(*id),
                _ => Ok(()),
            })
            .and_then(|()| apply_record(&mut model, record, &mut seen, &mut added))
            .map_err(|reason| ApplyError {
                index: Some(index),
                reason,
            })?;
    }
    model.version = set.to;
    Ok(model)
}

fn apply_record(
    model: &mut PageModel,
    record: &Change,
    seen: &mut HashSet<NodeId>,
    added_nodes: &mut HashSet<NodeId>,
) -> Result<(), ApplyErrorReason> {
    use ApplyErrorReason::*;

    match record {
        Change::Moved { id, .. }
        | Change::Text { id, .. }
        | Change::Value { id, .. }
        | Change::States { id, .. }
        | Change::Replaced { id, .. }
        | Change::BlockMeta { id, .. }
            if added_nodes.contains(id) =>
        {
            return Err(AddedNodeChanged(*id));
        }
        _ => {}
    }

    match record {
        Change::Added {
            parent,
            after,
            item,
        } => {
            if added_nodes.contains(parent) {
                return Err(AddedOutsideSubtree(*parent));
            }
            check_dialog_item(model, *parent, item)?;
            register(item, seen, added_nodes)?;
            let block = block_mut(model, *parent)?;
            let index = insertion_index(block, *after)?;
            block.items.insert(index, item.clone());
        }
        Change::Removed { id, item } => {
            let (items, index) = item_location(model, *id)?;
            if items[index] != *item {
                return Err(ItemMismatch(*id));
            }
            if let Some(added_id) = added_descendant(item, added_nodes) {
                return Err(DuplicateRecord(added_id));
            }
            items.remove(index);
        }
        Change::Moved { id, parent, after } => {
            let (items, index) = item_location(model, *id)?;
            let item = items.remove(index);
            if matches!(&item, Item::Block(block) if contains_block(block, *parent)) {
                return Err(MoveIntoSelf(*id));
            }
            check_dialog_item(model, *parent, &item)?;
            let block = block_mut(model, *parent)?;
            let index = insertion_index(block, *after)?;
            block.items.insert(index, item);
        }
        Change::Text { id, old, new } => {
            let Item::Text { text, .. } = item_mut(model, *id)? else {
                return Err(WrongItemKind(*id));
            };
            if text != old {
                return Err(TextMismatch(*id));
            }
            text.clone_from(new);
        }
        Change::Value { id, old, new } => {
            let Item::Control(control) = item_mut(model, *id)? else {
                return Err(WrongItemKind(*id));
            };
            if control.value != *old {
                return Err(ValueMismatch(*id));
            }
            control.value.clone_from(new);
        }
        Change::States { id, added, removed } => {
            let Item::Control(control) = item_mut(model, *id)? else {
                return Err(WrongItemKind(*id));
            };
            for state in removed {
                let index = control
                    .states
                    .iter()
                    .position(|current| current == state)
                    .ok_or_else(|| StateAbsent {
                        id: *id,
                        state: state.clone(),
                    })?;
                control.states.remove(index);
            }
            for state in added {
                if control.states.contains(state) {
                    return Err(StateAlreadyPresent {
                        id: *id,
                        state: state.clone(),
                    });
                }
                let index = control
                    .states
                    .partition_point(|current| state_key(current) < state_key(state));
                control.states.insert(index, state.clone());
            }
        }
        Change::Replaced { id, item } => {
            let existing = item_mut(model, *id)?;
            if !matches!(
                (&*existing, item),
                (Item::Text { .. }, Item::Text { .. }) | (Item::Control(_), Item::Control(_))
            ) {
                return Err(WrongItemKind(*id));
            }
            if item.id() != *id {
                return Err(ItemMismatch(*id));
            }
            check_state_order(item)?;
            existing.clone_from(item);
        }
        Change::BlockMeta {
            id,
            kind,
            key,
            label,
            stable,
            rows_below,
        } => {
            if (*id == model.dialogs.id) != (*kind == BlockKind::Dialogs) {
                return Err(InvalidDialogsKind(*id));
            }
            let block = block_mut(model, *id)?;
            block.kind.clone_from(kind);
            block.key.clone_from(key);
            block.label.clone_from(label);
            block.stable.clone_from(stable);
            block.rows_below = *rows_below;
        }
        Change::Meta {
            frames,
            truncated,
            ref_order,
        } => {
            model.frames.clone_from(frames);
            model.truncated.clone_from(truncated);
            model.ref_order.clone_from(ref_order);
        }
        Change::Title { old, new } => {
            if model.title != *old {
                return Err(TitleMismatch);
            }
            model.title.clone_from(new);
        }
        Change::Url { old, new } => {
            if model.url != *old {
                return Err(UrlMismatch);
            }
            model.url.clone_from(new);
        }
    }
    Ok(())
}

fn register(
    item: &Item,
    seen: &mut HashSet<NodeId>,
    nodes: &mut HashSet<NodeId>,
) -> Result<(), ApplyErrorReason> {
    if !seen.insert(item.id()) {
        return Err(ApplyErrorReason::DuplicateId(item.id()));
    }
    check_state_order(item)?;
    nodes.insert(item.id());
    if let Item::Block(block) = item {
        for child in &block.items {
            register(child, seen, nodes)?;
        }
    }
    Ok(())
}

fn check_state_order(item: &Item) -> Result<(), ApplyErrorReason> {
    if let Item::Control(control) = item
        && !control
            .states
            .windows(2)
            .all(|pair| state_key(&pair[0]) < state_key(&pair[1]))
    {
        return Err(ApplyErrorReason::InvalidStateOrder(control.id));
    }
    Ok(())
}

fn check_dialog_item(
    model: &PageModel,
    parent: NodeId,
    item: &Item,
) -> Result<(), ApplyErrorReason> {
    if parent == model.dialogs.id && !matches!(item, Item::Block(_)) {
        return Err(ApplyErrorReason::InvalidDialogItem(item.id()));
    }
    Ok(())
}

fn added_descendant(item: &Item, added: &HashSet<NodeId>) -> Option<NodeId> {
    if added.contains(&item.id()) {
        Some(item.id())
    } else if let Item::Block(block) = item {
        block
            .items
            .iter()
            .find_map(|child| added_descendant(child, added))
    } else {
        None
    }
}

fn insertion_index(block: &Block, after: Option<NodeId>) -> Result<usize, ApplyErrorReason> {
    match after {
        None => Ok(0),
        Some(id) => block
            .items
            .iter()
            .position(|item| item.id() == id)
            .map(|index| index + 1)
            .ok_or(ApplyErrorReason::InvalidAnchor(id)),
    }
}

fn contains_block(block: &Block, id: NodeId) -> bool {
    block.id == id
        || block
            .items
            .iter()
            .any(|item| matches!(item, Item::Block(nested) if contains_block(nested, id)))
}

fn block_mut(model: &mut PageModel, id: NodeId) -> Result<&mut Block, ApplyErrorReason> {
    fn find(block: &mut Block, id: NodeId) -> Option<&mut Block> {
        if block.id == id {
            Some(block)
        } else {
            block.items.iter_mut().find_map(|item| match item {
                Item::Block(nested) => find(nested, id),
                _ => None,
            })
        }
    }
    find(&mut model.body, id)
        .or_else(|| find(&mut model.dialogs, id))
        .ok_or(ApplyErrorReason::MissingBlock(id))
}

fn item_mut(model: &mut PageModel, id: NodeId) -> Result<&mut Item, ApplyErrorReason> {
    let (items, index) = item_location(model, id)?;
    Ok(&mut items[index])
}

fn item_location(
    model: &mut PageModel,
    id: NodeId,
) -> Result<(&mut Vec<Item>, usize), ApplyErrorReason> {
    fn find(items: &mut Vec<Item>, id: NodeId) -> Option<(&mut Vec<Item>, usize)> {
        if let Some(index) = items.iter().position(|item| item.id() == id) {
            return Some((items, index));
        }
        items.iter_mut().find_map(|item| match item {
            Item::Block(block) => find(&mut block.items, id),
            _ => None,
        })
    }
    find(&mut model.body.items, id)
        .or_else(|| find(&mut model.dialogs.items, id))
        .ok_or(ApplyErrorReason::MissingItem(id))
}
