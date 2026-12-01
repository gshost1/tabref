use serde::{Deserialize, Serialize};

use super::{BlockKind, FrameStats, SelectOption, SkippedFrame};

pub type TabId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NodeId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StableKey {
    pub key: String,
    pub ambiguous: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageModel {
    pub tab: TabId,
    pub version: u64,
    pub url: String,
    pub title: String,
    pub body: Block,
    pub dialogs: Block,
    pub ref_order: Vec<RefNode>,
    pub frames: Frames,
    pub truncated: Option<Truncation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub id: NodeId,
    pub kind: BlockKind,
    pub items: Vec<Item>,
    pub key: Option<String>,
    pub label: Option<String>,
    pub stable: Option<StableKey>,
    pub rows_below: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Item {
    Text { id: NodeId, text: String },
    Control(Control),
    Break { id: NodeId },
    Block(Block),
}

impl Item {
    pub fn id(&self) -> NodeId {
        match self {
            Self::Text { id, .. } | Self::Break { id } => *id,
            Self::Control(control) => control.id,
            Self::Block(block) => block.id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Control {
    pub id: NodeId,
    pub stable: StableKey,
    pub role: String,
    pub name: String,
    pub href: Option<String>,
    pub value: Option<String>,
    pub states: Vec<String>,
    pub options: Vec<SelectOption>,
    pub clickable: bool,
    pub addressable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefNode {
    pub id: NodeId,
    pub role: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frames {
    pub stats: FrameStats,
    pub skipped: Vec<SkippedFrame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Truncation {
    pub frames: Vec<TruncatedFrame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TruncatedFrame {
    pub frame: String,
    pub nodes_left: u32,
}
