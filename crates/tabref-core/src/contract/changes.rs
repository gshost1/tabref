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
    pub unchecked_blocks: u32,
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

pub(super) fn check_record_placement(
    record: &Change,
    index: usize,
    len: usize,
    past_headers: &mut bool,
) -> Result<(), ApplyError> {
    let reason = match record {
        Change::Title { .. } | Change::Url { .. } if *past_headers => {
            ApplyErrorReason::TitleOrUrlNotFirst
        }
        Change::Title { .. } | Change::Url { .. } => return Ok(()),
        Change::Meta { .. } if index + 1 != len => ApplyErrorReason::MetaNotLast,
        _ => {
            *past_headers = true;
            return Ok(());
        }
    };
    Err(ApplyError {
        index: Some(index),
        reason,
    })
}
