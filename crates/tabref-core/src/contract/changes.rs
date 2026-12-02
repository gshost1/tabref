use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::{
    ApplyError, ApplyErrorReason, BlockKind, Frames, Item, NodeId, RefNode, StableKey, Truncation,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    Changes(ChangeSet),
    Gone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub from: u64,
    pub to: u64,
    pub navigated: bool,
    pub overflow: bool,
    pub coverage: Coverage,
    pub churn: Vec<NodeId>,
    pub records: Vec<Change>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub unread_frames: u32,
    pub unchecked_elements: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added {
        parent: NodeId,
        after: Option<NodeId>,
        item: Item,
    },
    Removed {
        id: NodeId,
        item: Item,
    },
    Moved {
        id: NodeId,
        parent: NodeId,
        after: Option<NodeId>,
    },
    Text {
        id: NodeId,
        old: String,
        new: String,
    },
    Value {
        id: NodeId,
        old: Option<String>,
        new: Option<String>,
    },
    States {
        id: NodeId,
        added: Vec<String>,
        removed: Vec<String>,
    },
    Replaced {
        id: NodeId,
        item: Item,
    },
    BlockMeta {
        id: NodeId,
        kind: BlockKind,
        key: Option<String>,
        label: Option<String>,
        stable: Option<StableKey>,
        rows_below: Option<u32>,
    },
    Meta {
        frames: Frames,
        truncated: Option<Truncation>,
        ref_order: Vec<RefNode>,
    },
    Title {
        old: String,
        new: String,
    },
    Url {
        old: String,
        new: String,
    },
}

#[derive(Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum HeaderStage {
    #[default]
    Start,
    Title,
    Url,
    Body,
}

pub(super) fn check_record_placement(
    record: &Change,
    index: usize,
    len: usize,
    stage: &mut HeaderStage,
) -> Result<(), ApplyError> {
    let next = match record {
        Change::Title { .. } => HeaderStage::Title,
        Change::Url { .. } => HeaderStage::Url,
        Change::Meta { .. } if index + 1 != len => {
            return Err(ApplyError {
                index: Some(index),
                reason: ApplyErrorReason::MetaNotLast,
            });
        }
        _ => HeaderStage::Body,
    };
    if next != HeaderStage::Body && next <= *stage {
        return Err(ApplyError {
            index: Some(index),
            reason: ApplyErrorReason::TitleOrUrlNotFirst,
        });
    }
    *stage = next;
    Ok(())
}

#[derive(Default)]
pub(super) struct RecordEdits(HashMap<NodeId, u8>);

impl RecordEdits {
    pub(super) fn check(&mut self, record: &Change) -> Result<(), ApplyErrorReason> {
        const MOVED: u8 = 1 << 0;
        const TEXT: u8 = 1 << 1;
        const VALUE: u8 = 1 << 2;
        const STATES: u8 = 1 << 3;
        const REPLACED: u8 = 1 << 4;

        let (id, flag, incompatible) = match record {
            Change::Moved { id, .. } => (id, MOVED, 0),
            Change::Text { id, .. } => (id, TEXT, REPLACED),
            Change::Value { id, .. } => (id, VALUE, REPLACED),
            Change::States { id, .. } => (id, STATES, REPLACED),
            Change::Replaced { id, .. } => (id, REPLACED, TEXT | VALUE | STATES),
            _ => return Ok(()),
        };
        let seen = self.0.entry(*id).or_default();
        if *seen & (flag | incompatible) != 0 {
            return Err(ApplyErrorReason::DuplicateRecord(*id));
        }
        *seen |= flag;
        Ok(())
    }
}
