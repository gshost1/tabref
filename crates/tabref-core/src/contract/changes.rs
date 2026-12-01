use serde::{Deserialize, Serialize};

use super::{BlockKind, Frames, Item, NodeId, RefNode, StableKey, Truncation};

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
