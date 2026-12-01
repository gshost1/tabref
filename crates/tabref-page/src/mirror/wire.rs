use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub type NodeId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorEvent {
    pub session_id: String,
    pub frame_id: String,
    pub kind: MirrorEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirrorEventKind {
    Hello(Hello),
    Batch(Batch),
    Resync(Resync),
    ShadowCoverage(Resync),
    FrameGone,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Message {
    Hello(Hello),
    Batch(Batch),
    Resync(Resync),
}

#[derive(Default, Deserialize)]
pub(super) struct MessageHeader {
    pub(super) doc: String,
    pub(super) seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub v: u32,
    pub doc: String,
    pub seq: u64,
    pub url: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub v: u32,
    pub doc: String,
    pub seq: u64,
    pub url: String,
    #[serde(default)]
    pub title: String,
    pub records: Vec<Record>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resync {
    pub doc: String,
    pub seq: u64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Record {
    Children {
        target: NodeId,
        added: Vec<Subtree>,
        removed: Vec<NodeId>,
        prev: Option<NodeId>,
    },
    Attr {
        id: NodeId,
        name: String,
        value: Option<String>,
    },
    Text {
        id: NodeId,
        text: String,
    },
    Prop {
        id: NodeId,
        #[serde(flatten)]
        properties: Properties,
    },
    Facts {
        changed: Vec<VisibilityFact>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibilityFact(pub NodeId, pub String, pub String, pub String, pub bool);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dump {
    pub doc: String,
    pub seq: u64,
    pub url: String,
    #[serde(default)]
    pub title: String,
    pub roots: Vec<NodeId>,
    pub nodes: Vec<Node>,
    pub nodes_left: usize,
    #[serde(default)]
    pub opaque: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subtree {
    pub root: NodeId,
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub k: NodeKind,
    pub tag: Option<String>,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    pub text: Option<String>,
    #[serde(default)]
    pub kids: Vec<NodeId>,
    pub shadow: Option<NodeId>,
    #[serde(flatten)]
    pub properties: Properties,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    El,
    Text,
    Shadow,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Properties {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_indexes: Option<Vec<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forwarding_label: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assigned: Option<Vec<NodeId>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Facts {
    pub id: NodeId,
    pub display: String,
    pub visibility: String,
    pub content_visibility: String,
    pub rect: Rect,
    pub inert: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
